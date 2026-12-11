// Added for Dok. Licensed under Apache-2.0.
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::{AppHandle, Manager};
use tauri_plugin_store::StoreExt;
use zeroize::{Zeroize, Zeroizing};

use crate::modules::{secrets, ssh_profiles};

const SETTINGS: &str = "dok-settings.json";
const SPACES: &str = "dok-spaces.json";
const STORES: &[&str] = &[
    SETTINGS,
    "dok-custom-themes.json",
    "dok-ai-agents.json",
    "dok-ai-snippets.json",
    SPACES,
];
const PREFS: &[&str] = &[
    "dok.sidebar.width",
    "dok.sidebar.view",
    "dok.sidebar.collapsed",
    "dok.experimental.terminal-backend",
    "dok-ui-mini-window-geom",
];
const AI_ACCOUNTS: &[&str] = &[
    "openai-api-key",
    "anthropic-api-key",
    "google-api-key",
    "xai-api-key",
    "cerebras-api-key",
    "groq-api-key",
    "deepseek-api-key",
    "mistral-api-key",
    "openrouter-api-key",
    "openai-compatible-api-key",
];
const MAX_THEME: usize = 1024 * 1024;
const MAX_IMAGE_ENCODED: usize = 42 * 1024 * 1024;

type StoreValues = BTreeMap<String, Value>;

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BrowserData {
    pub(super) preferences: BTreeMap<String, String>,
    pub(super) background: Option<Background>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Background {
    id: String,
    mime: String,
    data: String,
}

#[derive(Deserialize, Serialize)]
#[serde(transparent)]
struct Secret(String);

impl Drop for Secret {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Payload {
    stores: BTreeMap<String, StoreValues>,
    themes: BTreeMap<String, String>,
    ssh: Vec<ssh_profiles::BackupConnection>,
    ai_keys: BTreeMap<String, Secret>,
    pub(super) browser: BrowserData,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    settings: usize,
    themes: usize,
    ssh_connections: usize,
    provider_keys: usize,
    background: bool,
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
}

fn valid_theme_id(id: &str) -> bool {
    if !valid_id(id) {
        return false;
    }
    let upper = id.to_ascii_uppercase();
    !matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        && !(upper.len() == 4
            && matches!(&upper[..3], "COM" | "LPT")
            && upper.as_bytes()[3].is_ascii_digit())
}

fn accounts(settings: Option<&StoreValues>) -> Result<BTreeSet<String>, String> {
    let mut accounts = AI_ACCOUNTS
        .iter()
        .map(|key| (*key).to_owned())
        .collect::<BTreeSet<_>>();
    if let Some(endpoints) = settings.and_then(|values| values.get("customEndpoints")) {
        let endpoints = endpoints
            .as_array()
            .ok_or("Invalid model endpoints in the backup.")?;
        for endpoint in endpoints {
            let id = endpoint
                .get("id")
                .and_then(Value::as_str)
                .filter(|id| valid_id(id))
                .ok_or("Invalid model endpoint in the backup.")?;
            accounts.insert(format!("compat-{id}-api-key"));
        }
    }
    Ok(accounts)
}

pub(super) fn read_limited(path: &Path, limit: usize) -> io::Result<Vec<u8>> {
    let file = fs::File::open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Choose a regular file.",
        ));
    }
    let mut bytes = Vec::new();
    file.take((limit + 1) as u64).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "The file exceeds the backup size limit.",
        ));
    }
    Ok(bytes)
}

pub(super) fn write_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Missing parent folder."))?;
    let mut pending = tempfile::NamedTempFile::new_in(dir)?;
    pending.write_all(bytes)?;
    pending.as_file().sync_all()?;
    pending
        .persist(path)
        .map(|_| ())
        .map_err(|error| error.error)
}

fn themes_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_config_dir()
        .map_err(|error| error.to_string())?
        .join("themes");
    match fs::symlink_metadata(&dir) {
        Ok(info) if !info.is_dir() || info.file_type().is_symlink() => {
            return Err("Dok's themes folder is not a regular directory.".into());
        }
        Ok(_) => (),
        Err(error) if error.kind() == io::ErrorKind::NotFound => (),
        Err(error) => return Err(error.to_string()),
    }
    Ok(dir)
}

fn collect_themes(dir: &Path) -> Result<BTreeMap<String, String>, String> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(error) => return Err(error.to_string()),
    };
    let mut themes = BTreeMap::new();
    for entry in entries {
        let entry = entry.map_err(|error| error.to_string())?;
        let path = entry.path();
        if path.extension().and_then(|value| value.to_str()) != Some("dok-theme")
            || !entry
                .file_type()
                .map_err(|error| error.to_string())?
                .is_file()
        {
            continue;
        }
        let id = path
            .file_stem()
            .and_then(|name| name.to_str())
            .filter(|id| valid_theme_id(id))
            .ok_or("Invalid custom theme filename.")?;
        let bytes = read_limited(&path, MAX_THEME).map_err(|error| error.to_string())?;
        themes.insert(
            id.into(),
            String::from_utf8(bytes).map_err(|_| "Invalid custom theme text.")?,
        );
    }
    Ok(themes)
}

impl Payload {
    pub(super) fn collect(
        app: &AppHandle,
        browser: BrowserData,
        encrypted: bool,
    ) -> Result<Self, String> {
        let stores = STORES
            .iter()
            .map(|name| {
                let store = app.store(name).map_err(|error| error.to_string())?;
                let values = store.entries().into_iter().filter(|(key, _)| {
                    // Open tabs are live session data, which the running app keeps saving.
                    *name != SPACES || matches!(key.as_str(), "spaces" | "activeId")
                });
                Ok(((*name).to_owned(), values.collect()))
            })
            .collect::<Result<BTreeMap<_, _>, String>>()?;
        let themes = collect_themes(&themes_dir(app)?)?;
        let (ssh, ai_keys) = if encrypted {
            let mut keys = BTreeMap::new();
            for account in accounts(stores.get(SETTINGS))? {
                if let Some(key) = secrets::backup_ai_key(app, &account)? {
                    keys.insert(account, Secret(key));
                }
            }
            (ssh_profiles::backup_connections(app)?, keys)
        } else {
            (Vec::new(), BTreeMap::new())
        };
        let payload = Self {
            stores,
            themes,
            ssh,
            ai_keys,
            browser,
        };
        payload.validate(encrypted)?;
        Ok(payload)
    }

    pub(super) fn parse(bytes: &[u8], encrypted: bool) -> Result<Self, String> {
        let payload: Self =
            serde_json::from_slice(bytes).map_err(|_| "Malformed Dok backup contents.")?;
        payload.validate(encrypted)?;
        Ok(payload)
    }

    fn validate(&self, encrypted: bool) -> Result<(), String> {
        if !encrypted && (!self.ssh.is_empty() || !self.ai_keys.is_empty()) {
            return Err("A backup containing credentials must be encrypted.".into());
        }
        if self
            .stores
            .keys()
            .any(|name| !STORES.contains(&name.as_str()))
            || self.stores.get(SPACES).is_some_and(|values| {
                values
                    .keys()
                    .any(|key| !matches!(key.as_str(), "spaces" | "activeId"))
            })
            || self
                .browser
                .preferences
                .iter()
                .any(|(name, value)| !PREFS.contains(&name.as_str()) || value.len() > 4096)
        {
            return Err("The backup includes unsupported settings.".into());
        }
        let settings = self.stores.get(SETTINGS);
        if let Some(image) = &self.browser.background {
            if !valid_id(&image.id)
                || settings
                    .and_then(|values| values.get("backgroundImageId"))
                    .and_then(Value::as_str)
                    != Some(image.id.as_str())
                || !matches!(
                    image.mime.as_str(),
                    "image/jpeg" | "image/png" | "image/gif" | "image/webp" | "image/apng"
                )
                || image.data.is_empty()
                || image.data.len() > MAX_IMAGE_ENCODED
                || !image
                    .data
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"+/=".contains(&byte))
            {
                return Err("Invalid background image in the backup.".into());
            }
        }
        let accounts = accounts(settings)?;
        if self.ai_keys.iter().any(|(account, secret)| {
            !accounts.contains(account) || secret.0.len() > 4096 || secret.0.contains('\0')
        }) {
            return Err("Invalid provider credentials in the backup.".into());
        }
        let mut theme_ids = BTreeSet::new();
        for (id, theme) in &self.themes {
            if !valid_theme_id(id)
                || !theme_ids.insert(id.to_ascii_lowercase())
                || theme.len() > MAX_THEME
            {
                return Err("Invalid custom theme in the backup.".into());
            }
            let theme: Value =
                serde_json::from_str(theme).map_err(|_| "Malformed custom theme in the backup.")?;
            if theme.get("id").and_then(Value::as_str) != Some(id.as_str()) {
                return Err("Invalid custom theme ID in the backup.".into());
            }
        }
        ssh_profiles::validate_backup_connections(&self.ssh)
    }

    pub(super) fn summary(&self) -> Summary {
        Summary {
            settings: self.stores.values().map(BTreeMap::len).sum::<usize>()
                + self.browser.preferences.len(),
            themes: self.themes.len(),
            ssh_connections: self.ssh.len(),
            provider_keys: self.ai_keys.len(),
            background: self.browser.background.is_some(),
        }
    }

    pub(super) fn restore(&self, app: &AppHandle) -> Result<(), String> {
        // Take snapshots before writing. Only entries present in the backup are overwritten.
        let stores = self
            .stores
            .iter()
            .map(|(name, values)| {
                let store = app.store(name).map_err(|error| error.to_string())?;
                let previous = values
                    .keys()
                    .map(|key| (key, store.get(key)))
                    .collect::<Vec<_>>();
                Ok((store, values, previous))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let keys = self
            .ai_keys
            .iter()
            .map(|(account, secret)| {
                let previous = secrets::backup_ai_key(app, account)?.map(Zeroizing::new);
                Ok((account, secret, previous))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let dir = themes_dir(app)?;
        let themes = self
            .themes
            .iter()
            .map(|(id, theme)| {
                let path = dir.join(format!("{id}.dok-theme"));
                let previous = match fs::symlink_metadata(&path) {
                    Ok(info) if info.is_file() && !info.file_type().is_symlink() => {
                        Some(read_limited(&path, MAX_THEME).map_err(|error| error.to_string())?)
                    }
                    Ok(_) => return Err("A destination theme is not a regular file.".into()),
                    Err(error) if error.kind() == io::ErrorKind::NotFound => None,
                    Err(error) => return Err(error.to_string()),
                };
                Ok((path, theme, previous))
            })
            .collect::<Result<Vec<_>, String>>()?;
        if !themes.is_empty() {
            fs::create_dir_all(dir).map_err(|error| error.to_string())?;
        }
        let (mut written_stores, mut written_themes, mut written_keys) = (0, 0, 0);
        let result = (|| {
            for (store, values, _) in &stores {
                written_stores += 1;
                for (key, value) in *values {
                    store.set(key, value.clone());
                }
                store.save().map_err(|error| error.to_string())?;
            }
            for (path, theme, _) in &themes {
                written_themes += 1;
                write_file(path, theme.as_bytes()).map_err(|error| error.to_string())?;
            }
            for (account, secret, _) in &keys {
                written_keys += 1;
                secrets::restore_ai_key(app, account, Some(&secret.0))?;
            }
            if !self.ssh.is_empty() {
                ssh_profiles::restore_connections(app, &self.ssh)?;
            }
            Ok(())
        })();
        if let Err(error) = result {
            let mut rolled_back = true;
            for (account, _, previous) in keys[..written_keys].iter().rev() {
                rolled_back &= secrets::restore_ai_key(
                    app,
                    account,
                    previous.as_ref().map(|key| key.as_str()),
                )
                .is_ok();
            }
            for (path, _, previous) in themes[..written_themes].iter().rev() {
                rolled_back &= match previous {
                    Some(bytes) => write_file(path, bytes).is_ok(),
                    None => match fs::remove_file(path) {
                        Ok(()) => true,
                        Err(error) => error.kind() == io::ErrorKind::NotFound,
                    },
                };
            }
            for (store, _, previous) in stores[..written_stores].iter().rev() {
                for (key, value) in previous {
                    if let Some(value) = value {
                        store.set(*key, value.clone());
                    } else {
                        store.delete(*key);
                    }
                }
                rolled_back &= store.save().is_ok();
            }
            return Err(if rolled_back {
                error
            } else {
                format!("{error} Could not fully restore the previous configuration.")
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn backup_carries_ssh_and_model_credentials_only_in_encrypted_files() {
        let json = json!({
            "stores": { "dok-settings.json": { "theme": "dark", "customEndpoints": [{ "id": "office" }] } },
            "themes": {},
            "ssh": [
                { "id": "0123456789abcdef0123456789abcdef", "name": "Lab", "host": "lab.example", "port": 22, "username": "alex", "authentication": "password", "credential": "secret" },
                { "id": "1123456789abcdef0123456789abcdef", "name": "Key", "host": "lab.example", "port": 22, "username": "alex", "authentication": "privateKey", "credential": "-----BEGIN OPENSSH PRIVATE KEY-----\nbody\n-----END OPENSSH PRIVATE KEY-----\n" },
            ],
            "ai_keys": { "compat-office-api-key": "provider-key" },
            "browser": { "preferences": { "dok.sidebar.view": "ssh" }, "background": null }
        });
        let bytes = serde_json::to_vec(&json).unwrap();
        assert!(Payload::parse(&bytes, false).is_err());
        let encrypted = super::super::format::encode(&bytes, Some("backup password")).unwrap();
        let decoded = super::super::format::decode(&encrypted, Some("backup password")).unwrap();
        let imported = Payload::parse(&decoded, true).unwrap();
        assert_eq!(imported.summary().ssh_connections, 2);
        assert_eq!(imported.summary().provider_keys, 1);
        assert_eq!(serde_json::to_value(&imported).unwrap(), json);
    }

    #[test]
    fn backup_rejects_unrecognized_store_paths_and_reserved_theme_names() {
        let mut json = json!({
            "stores": { "../outside.json": {} },
            "themes": {}, "ssh": [], "ai_keys": {},
            "browser": { "preferences": {}, "background": null }
        });
        assert!(Payload::parse(&serde_json::to_vec(&json).unwrap(), false).is_err());
        json["stores"] = json!({});
        json["themes"] = json!({ "NUL": "{\"id\":\"NUL\"}" });
        assert!(Payload::parse(&serde_json::to_vec(&json).unwrap(), false).is_err());
        json["themes"] = json!({ "mint": "{\"id\":\"mint\"}" });
        assert!(Payload::parse(&serde_json::to_vec(&json).unwrap(), false).is_ok());
    }
}
