// Added for Dok. Licensed under Apache-2.0.
use std::fs;
use std::io::{self, Write};
use std::net::IpAddr;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, WebviewWindow};

use super::{fs::blocking, secrets};

const MAX_KEY_BYTES: usize = 32 * 1024;
// A Windows generic credential can store at most 2,560 bytes. Keep the
// slots small enough for UTF-16 as well as UTF-8.
const PART_BYTES: usize = 1024;
const MAX_PARTS: usize = MAX_KEY_BYTES.div_ceil(PART_BYTES) + 1;

#[derive(Clone, Copy, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Authentication {
    Password,
    PrivateKey,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewProfile {
    #[serde(flatten)]
    details: ProfileDetails,
    credential: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditProfile {
    #[serde(flatten)]
    details: ProfileDetails,
    credential: Option<String>,
}

#[derive(Deserialize)]
struct ProfileDetails {
    name: String,
    host: String,
    port: u16,
    username: String,
    authentication: Authentication,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) host: String,
    pub(super) port: u16,
    pub(super) username: String,
    pub(super) authentication: Authentication,
}

impl From<&Profile> for ProfileDetails {
    fn from(profile: &Profile) -> Self {
        Self {
            name: profile.name.clone(),
            host: profile.host.clone(),
            port: profile.port,
            username: profile.username.clone(),
            authentication: profile.authentication,
        }
    }
}

#[derive(Deserialize, Serialize)]
pub(super) struct BackupConnection {
    #[serde(flatten)]
    pub(super) profile: Profile,
    credential: String,
}

impl Drop for BackupConnection {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.credential.zeroize();
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct SavedProfile {
    #[serde(flatten)]
    profile: Profile,
    credential_parts: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    credential_id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    retired_credentials: Vec<CredentialSlot>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    deleted: bool,
}

#[derive(Clone, Deserialize, Serialize)]
struct CredentialSlot {
    id: String,
    parts: usize,
}

impl SavedProfile {
    fn credential_slot(&self) -> CredentialSlot {
        CredentialSlot {
            id: self
                .credential_id
                .as_ref()
                .unwrap_or(&self.profile.id)
                .clone(),
            parts: self.credential_parts,
        }
    }
}

trait CredentialStore {
    fn write(&self, slot: &CredentialSlot, parts: &[&str]) -> Result<(), String>;
    fn remove(&self, slot: &CredentialSlot) -> Result<(), String>;
}

impl CredentialStore for AppHandle {
    fn write(&self, slot: &CredentialSlot, parts: &[&str]) -> Result<(), String> {
        secrets::write_ssh_credential(self, &slot.id, parts)
    }

    fn remove(&self, slot: &CredentialSlot) -> Result<(), String> {
        secrets::remove_ssh_credential(self, &slot.id, slot.parts)
    }
}

fn valid_host(host: &str) -> bool {
    if host.parse::<IpAddr>().is_ok() {
        return true;
    }
    let name = host.strip_suffix('.').unwrap_or(host);
    name.len() <= 253
        && name.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

fn normalize_key(key: &str) -> Result<String, String> {
    if key.len() > MAX_KEY_BYTES || !key.is_ascii() || key.contains('\0') {
        return Err("Choose a text private key up to 32 KB.".into());
    }
    let key = key.trim().replace("\r\n", "\n");
    let mut lines = key.lines();
    let first = lines.next().unwrap_or_default();
    let pem_kind = first
        .strip_prefix("-----BEGIN ")
        .and_then(|value| value.strip_suffix("-----"));
    let valid = match pem_kind {
        Some(
            kind @ ("OPENSSH PRIVATE KEY"
            | "PRIVATE KEY"
            | "ENCRYPTED PRIVATE KEY"
            | "RSA PRIVATE KEY"
            | "EC PRIVATE KEY"
            | "DSA PRIVATE KEY"),
        ) => {
            let end = format!("-----END {kind}-----");
            lines.next_back() == Some(end.as_str()) && lines.any(|line| !line.trim().is_empty())
        }
        _ => {
            (first.starts_with("PuTTY-User-Key-File-2: ")
                || first.starts_with("PuTTY-User-Key-File-3: "))
                && lines.any(|line| line.starts_with("Private-Lines: "))
        }
    };
    if !valid {
        return Err("Import or paste a private key in OpenSSH, PEM, or PuTTY format.".into());
    }
    Ok(format!("{key}\n"))
}

fn normalize_details(input: ProfileDetails, id: String) -> Result<Profile, String> {
    let ProfileDetails {
        name,
        host,
        port,
        username,
        authentication,
    } = input;
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
        return Err("Enter a connection name of up to 80 characters.".into());
    }
    let host = host.trim();
    let host = host
        .strip_prefix('[')
        .and_then(|value| value.strip_suffix(']'))
        .filter(|value| value.parse::<std::net::Ipv6Addr>().is_ok())
        .unwrap_or(host);
    if !valid_host(host) {
        return Err("Enter a hostname or IP address.".into());
    }
    if port == 0 {
        return Err("Enter a port from 1 to 65535.".into());
    }
    let username = username.trim();
    if username.is_empty()
        || username.chars().count() > 64
        || username
            .chars()
            .any(|c| c.is_whitespace() || c.is_control())
    {
        return Err("Enter a username of up to 64 characters with no spaces.".into());
    }
    Ok(Profile {
        id,
        name: name.into(),
        host: host.into(),
        port,
        username: username.into(),
        authentication,
    })
}

fn normalize_credential(
    authentication: Authentication,
    credential: String,
) -> Result<String, String> {
    match authentication {
        Authentication::Password => {
            if credential.is_empty()
                || credential.len() > PART_BYTES
                || credential.chars().any(char::is_control)
            {
                return Err("Enter a password of up to 1 KB with no control characters.".into());
            }
            Ok(credential)
        }
        Authentication::PrivateKey => normalize_key(&credential),
    }
}

fn locked_dir(app: &AppHandle) -> Result<(PathBuf, fs::File), String> {
    let dir = app
        .path()
        .app_local_data_dir()
        .map_err(|error| error.to_string())?
        .join("ssh-profiles");
    fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("profiles.lock"))
        .map_err(|error| error.to_string())?;
    lock.lock().map_err(|error| error.to_string())?;
    Ok((dir, lock))
}

fn valid_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

fn new_id() -> Result<String, String> {
    let mut random = [0; 16];
    getrandom::fill(&mut random).map_err(|_| "Could not create an SSH profile ID.")?;
    Ok(format!("{:032x}", u128::from_be_bytes(random)))
}

fn profile_path(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.json"))
}

fn read_profile(dir: &Path, id: &str) -> Result<Option<SavedProfile>, String> {
    if !valid_id(id) {
        return Err("Invalid SSH profile ID.".into());
    }
    let data = match fs::read(profile_path(dir, id)) {
        Ok(data) => data,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    let saved: SavedProfile =
        serde_json::from_slice(&data).map_err(|_| "Could not read the saved SSH profile.")?;
    let slot = saved.credential_slot();
    if saved.profile.id != id
        || !valid_slot(&slot)
        || saved
            .retired_credentials
            .iter()
            .any(|retired| !valid_slot(retired) || retired.id == slot.id)
    {
        return Err("Invalid saved SSH profile.".into());
    }
    Ok(Some(saved))
}

fn valid_slot(slot: &CredentialSlot) -> bool {
    valid_id(&slot.id) && (1..=MAX_PARTS).contains(&slot.parts)
}

pub(super) fn load_credential(app: &AppHandle, id: &str) -> Result<(Profile, String), String> {
    let (dir, _lock) = locked_dir(app)?;
    let saved = read_profile(&dir, id)?
        .filter(|saved| !saved.deleted)
        .ok_or("This saved SSH connection no longer exists.")?;
    read_credential(app, saved)
}

fn read_credential(app: &AppHandle, saved: SavedProfile) -> Result<(Profile, String), String> {
    let slot = saved.credential_slot();
    let credential = secrets::read_ssh_credential(app, &slot.id, slot.parts)
        .map_err(|_| "Could not access the saved SSH credential.")?;
    // Validate the stored data again before using it in a process launch.
    let profile = normalize_details(
        ProfileDetails {
            name: saved.profile.name,
            host: saved.profile.host,
            port: saved.profile.port,
            username: saved.profile.username,
            authentication: saved.profile.authentication,
        },
        saved.profile.id,
    )?;
    let credential = normalize_credential(profile.authentication, credential)?;
    Ok((profile, credential))
}

fn list_profiles(dir: &Path, vault: &impl CredentialStore) -> Result<Vec<Profile>, String> {
    let mut profiles = Vec::new();
    for entry in fs::read_dir(dir).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("json")
            || !entry
                .file_type()
                .map_err(|error| error.to_string())?
                .is_file()
        {
            continue;
        }
        let id = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or_default();
        let Some(mut saved) = read_profile(dir, id)? else {
            continue;
        };
        finish_cleanup(dir, &mut saved, vault);
        if !saved.deleted {
            profiles.push(saved.profile);
        }
    }
    profiles.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
    Ok(profiles)
}

fn save_profile(dir: &Path, saved: &SavedProfile, create: bool) -> Result<(), String> {
    let mut pending = tempfile::NamedTempFile::new_in(dir).map_err(|error| error.to_string())?;
    serde_json::to_writer(&mut pending, saved).map_err(|error| error.to_string())?;
    pending.flush().map_err(|error| error.to_string())?;
    pending
        .as_file()
        .sync_all()
        .map_err(|error| error.to_string())?;
    let path = profile_path(dir, &saved.profile.id);
    if create {
        pending.persist_noclobber(path)
    } else {
        pending.persist(path)
    }
    .map_err(|error| error.error.to_string())?;
    Ok(())
}

// Tombstones and retired slots stay on disk until vault cleanup succeeds.
// Replaying removal by slot is safe even if the last attempt reached only
// some of the keyring entries.
fn finish_cleanup(dir: &Path, saved: &mut SavedProfile, vault: &impl CredentialStore) {
    let before = saved.retired_credentials.len();
    saved
        .retired_credentials
        .retain(|slot| vault.remove(slot).is_err());
    if saved.deleted && saved.retired_credentials.is_empty() {
        if vault.remove(&saved.credential_slot()).is_ok() {
            if let Err(error) = fs::remove_file(profile_path(dir, &saved.profile.id)) {
                if error.kind() != io::ErrorKind::NotFound {
                    log::warn!("Could not finish deleting an SSH profile");
                }
            }
            return;
        }
        log::warn!("SSH credential cleanup will be retried");
    }
    if saved.retired_credentials.len() != before && save_profile(dir, saved, false).is_err() {
        log::warn!("Could not record completed SSH credential cleanup");
    }
}

fn credential_parts(credential: &str) -> Vec<&str> {
    // Normalization restricts keys to ASCII and passwords to a single slot.
    credential
        .as_bytes()
        .chunks(PART_BYTES)
        .map(|bytes| std::str::from_utf8(bytes).expect("validated SSH credential boundaries"))
        .collect()
}

fn add_profile(
    dir: &Path,
    input: NewProfile,
    vault: &impl CredentialStore,
) -> Result<Profile, String> {
    save_new_profile(dir, new_id()?, input, vault)
}

fn save_new_profile(
    dir: &Path,
    id: String,
    input: NewProfile,
    vault: &impl CredentialStore,
) -> Result<Profile, String> {
    let profile = normalize_details(input.details, id)?;
    let credential = normalize_credential(profile.authentication, input.credential)?;
    let parts = credential_parts(&credential);
    let mut saved = SavedProfile {
        profile,
        credential_parts: parts.len(),
        credential_id: None,
        retired_credentials: Vec::new(),
        deleted: true,
    };
    save_profile(dir, &saved, true)?;
    let result = vault
        .write(&saved.credential_slot(), &parts)
        .map_err(|_| vault_error())
        .and_then(|()| {
            saved.deleted = false;
            save_profile(dir, &saved, false)
        });
    if let Err(error) = result {
        saved.deleted = true;
        finish_cleanup(dir, &mut saved, vault);
        return Err(error);
    }
    Ok(saved.profile)
}

fn vault_error() -> String {
    "Could not save the SSH credential in Dok's protected storage.".into()
}

fn update_profile(
    dir: &Path,
    id: &str,
    input: EditProfile,
    vault: &impl CredentialStore,
) -> Result<Profile, String> {
    let mut saved = read_profile(dir, id)?
        .filter(|saved| !saved.deleted)
        .ok_or("This saved SSH connection no longer exists.")?;
    let next = normalize_details(input.details, id.into())?;
    if let Some(credential) = input.credential {
        let credential = normalize_credential(next.authentication, credential)?;
        let parts = credential_parts(&credential);
        let slot = CredentialSlot {
            id: new_id()?,
            parts: parts.len(),
        };
        finish_cleanup(dir, &mut saved, vault);
        // Journal the new slot before writing it. Until publication, the
        // existing profile still points to its previous complete credential.
        saved.retired_credentials.push(slot.clone());
        save_profile(dir, &saved, false)?;
        if vault.write(&slot, &parts).is_err() {
            finish_cleanup(dir, &mut saved, vault);
            return Err(vault_error());
        }
        saved.retired_credentials.pop();
        saved.retired_credentials.push(saved.credential_slot());
        saved.credential_parts = slot.parts;
        saved.credential_id = Some(slot.id);
    } else if saved.profile.authentication != next.authentication {
        return Err("Enter a new credential when changing the authentication method.".into());
    }
    saved.profile = next;
    save_profile(dir, &saved, false)?;
    finish_cleanup(dir, &mut saved, vault);
    Ok(saved.profile)
}

fn delete_profile(dir: &Path, id: &str, vault: &impl CredentialStore) -> Result<(), String> {
    let Some(mut saved) = read_profile(dir, id)? else {
        return Ok(());
    };
    saved.deleted = true;
    save_profile(dir, &saved, false)?;
    finish_cleanup(dir, &mut saved, vault);
    Ok(())
}

pub(super) fn backup_connections(app: &AppHandle) -> Result<Vec<BackupConnection>, String> {
    let (dir, _lock) = locked_dir(app)?;
    list_profiles(&dir, app)?
        .into_iter()
        .map(|profile| {
            let saved = read_profile(&dir, &profile.id)?.ok_or("SSH profile disappeared.")?;
            let (profile, credential) = read_credential(app, saved)?;
            Ok(BackupConnection {
                profile,
                credential,
            })
        })
        .collect()
}

pub(super) fn validate_backup_connections(connections: &[BackupConnection]) -> Result<(), String> {
    let mut ids = std::collections::HashSet::new();
    for connection in connections {
        let profile = &connection.profile;
        if !valid_id(&profile.id) || !ids.insert(&profile.id) {
            return Err("The backup contains invalid or duplicate SSH profiles.".into());
        }
        normalize_details(profile.into(), profile.id.clone())?;
        let _credential = zeroize::Zeroizing::new(normalize_credential(
            profile.authentication,
            connection.credential.clone(),
        )?);
    }
    Ok(())
}

pub(super) fn restore_connections(
    app: &AppHandle,
    connections: &[BackupConnection],
) -> Result<(), String> {
    let (dir, _lock) = locked_dir(app)?;
    let previous = connections
        .iter()
        .map(|connection| {
            let Some(mut saved) = read_profile(&dir, &connection.profile.id)? else {
                return Ok(None);
            };
            if saved.deleted {
                finish_cleanup(&dir, &mut saved, app);
                if read_profile(&dir, &connection.profile.id)?.is_some() {
                    return Err("Could not finish cleaning up a deleted SSH profile.".into());
                }
                return Ok(None);
            }
            let (profile, credential) = read_credential(app, saved)?;
            Ok(Some(BackupConnection {
                profile,
                credential,
            }))
        })
        .collect::<Result<Vec<_>, String>>()?;

    for (index, connection) in connections.iter().enumerate() {
        if let Err(error) = restore_connection(&dir, app, connection, previous[index].is_some()) {
            let mut rolled_back = true;
            for (imported, old) in connections[..=index].iter().zip(&previous).rev() {
                rolled_back &= match old {
                    Some(old) => restore_connection(&dir, app, old, true).is_ok(),
                    None => delete_profile(&dir, &imported.profile.id, app).is_ok(),
                };
            }
            return Err(if rolled_back {
                error
            } else {
                format!("{error} Could not fully restore the previous SSH profiles.")
            });
        }
    }
    Ok(())
}

fn restore_connection(
    dir: &Path,
    vault: &impl CredentialStore,
    connection: &BackupConnection,
    exists: bool,
) -> Result<Profile, String> {
    let id = &connection.profile.id;
    let details = (&connection.profile).into();
    let credential = connection.credential.clone();
    if exists {
        update_profile(
            dir,
            id,
            EditProfile {
                details,
                credential: Some(credential),
            },
            vault,
        )
    } else {
        save_new_profile(
            dir,
            id.clone(),
            NewProfile {
                details,
                credential,
            },
            vault,
        )
    }
}

fn ensure_main_window(window: &WebviewWindow) -> Result<(), String> {
    if window.label() != "main" {
        return Err("Open SSH connections from the main Dok window.".into());
    }
    Ok(())
}

#[tauri::command]
pub async fn ssh_profiles_list(
    app: AppHandle,
    window: WebviewWindow,
) -> Result<Vec<Profile>, String> {
    ensure_main_window(&window)?;
    blocking(move || {
        let (dir, _lock) = locked_dir(&app)?;
        list_profiles(&dir, &app)
    })
    .await
}

#[tauri::command]
pub async fn ssh_profile_add(
    app: AppHandle,
    window: WebviewWindow,
    input: NewProfile,
) -> Result<Profile, String> {
    ensure_main_window(&window)?;
    blocking(move || {
        let (dir, _lock) = locked_dir(&app)?;
        add_profile(&dir, input, &app)
    })
    .await
}

#[tauri::command]
pub async fn ssh_profile_update(
    app: AppHandle,
    window: WebviewWindow,
    id: String,
    input: EditProfile,
) -> Result<Profile, String> {
    ensure_main_window(&window)?;
    blocking(move || {
        let (dir, _lock) = locked_dir(&app)?;
        update_profile(&dir, &id, input, &app)
    })
    .await
}

#[tauri::command]
pub async fn ssh_profile_delete(
    app: AppHandle,
    window: WebviewWindow,
    id: String,
) -> Result<(), String> {
    ensure_main_window(&window)?;
    blocking(move || {
        let (dir, _lock) = locked_dir(&app)?;
        delete_profile(&dir, &id, &app)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::collections::HashMap;

    const OLD_ID: &str = "0123456789abcdef0123456789abcdef";

    #[derive(Default)]
    struct Vault {
        slots: RefCell<HashMap<String, String>>,
        fail_write: Cell<bool>,
        fail_remove: Cell<bool>,
    }

    impl CredentialStore for Vault {
        fn write(&self, slot: &CredentialSlot, parts: &[&str]) -> Result<(), String> {
            if self.fail_write.get() {
                self.slots
                    .borrow_mut()
                    .insert(slot.id.clone(), "partial".into());
                return Err("write interrupted".into());
            }
            self.slots
                .borrow_mut()
                .insert(slot.id.clone(), parts.concat());
            Ok(())
        }

        fn remove(&self, slot: &CredentialSlot) -> Result<(), String> {
            if self.fail_remove.get() {
                return Err("vault unavailable".into());
            }
            self.slots.borrow_mut().remove(&slot.id);
            Ok(())
        }
    }

    fn details(name: &str, host: &str, authentication: Authentication) -> ProfileDetails {
        ProfileDetails {
            name: name.into(),
            host: host.into(),
            port: 2222,
            username: "alex".into(),
            authentication,
        }
    }

    fn add(dir: &Path, vault: &Vault) -> Profile {
        add_profile(
            dir,
            NewProfile {
                details: details(" Lab ", "[2001:db8::2]", Authentication::Password),
                credential: " pass word ".into(),
            },
            vault,
        )
        .unwrap()
    }

    #[test]
    fn persists_metadata_without_credentials_and_restores_the_list() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::default();
        assert!(list_profiles(dir.path(), &vault).unwrap().is_empty());
        let saved = add(dir.path(), &vault);
        let data = fs::read_to_string(profile_path(dir.path(), &saved.id)).unwrap();
        assert!(!data.contains(" pass word "));
        let profiles = list_profiles(dir.path(), &vault).unwrap();
        assert_eq!(profiles.len(), 1);
        assert_eq!(profiles[0].name, "Lab");
        assert_eq!(profiles[0].host, "2001:db8::2");
        assert_eq!(profiles[0].port, 2222);
        assert!(!serde_json::to_string(&profiles[0])
            .unwrap()
            .contains("credential"));
    }

    #[test]
    fn edits_legacy_profiles_with_the_same_id_and_rotates_credentials() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::default();
        let path = profile_path(dir.path(), OLD_ID);
        fs::write(
            &path,
            serde_json::to_vec(&serde_json::json!({
                "id": OLD_ID, "name": "Old", "host": "old.example", "port": 22, "username": "alex",
                "authentication": "password", "credentialParts": 1,
            }))
            .unwrap(),
        )
        .unwrap();
        vault
            .slots
            .borrow_mut()
            .insert(OLD_ID.into(), "old password".into());
        let saved = update_profile(
            dir.path(),
            OLD_ID,
            EditProfile {
                details: details("Renamed", "new.example", Authentication::Password),
                credential: None,
            },
            &vault,
        )
        .unwrap();
        assert_eq!(saved.id, OLD_ID);
        assert_eq!(vault.slots.borrow()[OLD_ID], "old password");
        assert!(update_profile(
            dir.path(),
            OLD_ID,
            EditProfile {
                details: details("Renamed", "new.example", Authentication::PrivateKey),
                credential: None,
            },
            &vault
        )
        .is_err());

        let key = "-----BEGIN OPENSSH PRIVATE KEY-----\nbody\n-----END OPENSSH PRIVATE KEY-----\n";
        let saved = update_profile(
            dir.path(),
            OLD_ID,
            EditProfile {
                details: details("Renamed", "new.example", Authentication::PrivateKey),
                credential: Some(key.into()),
            },
            &vault,
        )
        .unwrap();
        let active_slot = read_profile(dir.path(), &saved.id)
            .unwrap()
            .unwrap()
            .credential_slot();
        assert_ne!(active_slot.id, OLD_ID);
        assert!(!vault.slots.borrow().contains_key(OLD_ID));
        assert_eq!(vault.slots.borrow()[&active_slot.id], key);
        assert_eq!(
            list_profiles(dir.path(), &vault).unwrap()[0].host,
            "new.example"
        );
    }

    #[test]
    fn partial_vault_writes_and_failed_deletion_remain_recoverable() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::default();
        let saved = add(dir.path(), &vault);
        vault.fail_write.set(true);
        vault.fail_remove.set(true);
        assert!(update_profile(
            dir.path(),
            &saved.id,
            EditProfile {
                details: details("Renamed", "new.example", Authentication::Password),
                credential: Some("replacement-password".into()),
            },
            &vault
        )
        .is_err());
        let existing = read_profile(dir.path(), &saved.id).unwrap().unwrap();
        assert_eq!(existing.profile.name, "Lab");
        assert_eq!(
            vault.slots.borrow()[&existing.credential_slot().id],
            " pass word "
        );
        assert_eq!(existing.retired_credentials.len(), 1);

        assert!(delete_profile(dir.path(), "../untrusted", &vault).is_err());
        delete_profile(dir.path(), &saved.id, &vault).unwrap();
        assert!(list_profiles(dir.path(), &vault).unwrap().is_empty());
        assert!(profile_path(dir.path(), &saved.id).exists());
        vault.fail_remove.set(false);
        assert!(list_profiles(dir.path(), &vault).unwrap().is_empty());
        assert!(!profile_path(dir.path(), &saved.id).exists());
        assert!(vault.slots.borrow().is_empty());
        delete_profile(dir.path(), &saved.id, &vault).unwrap();
    }

    #[test]
    fn restores_backup_connection_ids_and_replaces_the_vault_credential() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::default();
        let mut connection = BackupConnection {
            profile: normalize_details(
                details("Lab", "lab.example", Authentication::Password),
                OLD_ID.into(),
            )
            .unwrap(),
            credential: "saved-password".into(),
        };
        let restored = restore_connection(dir.path(), &vault, &connection, false).unwrap();
        assert_eq!(restored.id, OLD_ID);
        assert_eq!(vault.slots.borrow()[OLD_ID], "saved-password");
        connection.profile.authentication = Authentication::PrivateKey;
        connection.credential =
            "-----BEGIN OPENSSH PRIVATE KEY-----\nkey\n-----END OPENSSH PRIVATE KEY-----\n".into();
        restore_connection(dir.path(), &vault, &connection, true).unwrap();
        let saved = read_profile(dir.path(), OLD_ID).unwrap().unwrap();
        assert_eq!(
            vault.slots.borrow()[&saved.credential_slot().id],
            connection.credential
        );
        assert!(!vault.slots.borrow().contains_key(OLD_ID));
    }

    #[test]
    fn validates_endpoints_and_private_key_envelopes() {
        assert!(valid_host("jump.example.org."));
        assert!(!valid_host("https://jump.example.org"));
        assert!(!valid_host("-oProxyCommand=example"));
        assert!(!valid_host("jump.example.org:22"));
        let mut profile = details("Lab", "jump.example.org", Authentication::Password);
        profile.port = 0;
        assert!(normalize_details(profile, OLD_ID.into()).is_err());
        let key =
            "-----BEGIN OPENSSH PRIVATE KEY-----\r\nbody\r\n-----END OPENSSH PRIVATE KEY-----";
        assert_eq!(
            normalize_key(key).unwrap(),
            key.replace("\r\n", "\n") + "\n"
        );
        assert!(normalize_key("ssh-ed25519 abc public@example").is_err());
        assert!(normalize_key("-----BEGIN PRIVATE KEY-----\n-----END PRIVATE KEY-----").is_err());
    }
}
