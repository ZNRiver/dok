// Modified for Dok from Terax by Crynta. See NOTICE.
//! Secret storage with platform-appropriate backends.
//!
//! - macOS: macOS Keychain (via `keyring` crate)
//! - Windows: Credential Manager (via `keyring` crate)
//! - Linux: a file in the app's local data dir, mode 0600. The default
//!   `keyring` backend on Linux is the Secret Service over D-Bus, which
//!   silently fails on systems without gnome-keyring/kwallet (and on the
//!   "login" collection not being created). For an open-source desktop
//!   app shipped via AppImage/deb/rpm, we cannot assume a keyring daemon
//!   exists. The file backend is the same approach Brave/Chromium fall
//!   back to in that scenario; user-only file permissions provide the
//!   isolation the secret-service collection would have otherwise.
//!
//! The frontend talks to `secrets_get`, `secrets_set`, `secrets_delete`,
//! and `secrets_get_all` — no platform branching in JS.
//!
//! All commands take `&AppHandle` so we can resolve the data directory
//! once via Tauri's path API.

use std::sync::Mutex;

use tauri::{AppHandle, Manager};

const SSH_SERVICE: &str = "app.dok.terminal.ssh";

fn public_service<'a>(
    service: &str,
    accounts: impl IntoIterator<Item = &'a str>,
) -> Result<(), String> {
    if service.eq_ignore_ascii_case(SSH_SERVICE)
        || service.contains('\0')
        || accounts.into_iter().any(|account| account.contains('\0'))
    {
        return Err("SSH credentials require the SSH profile commands".into());
    }
    Ok(())
}

#[cfg(any(target_os = "linux", all(test, unix)))]
use std::collections::HashMap;
#[cfg(any(target_os = "linux", all(test, unix)))]
use std::fs;
#[cfg(target_os = "linux")]
use std::path::PathBuf;

#[derive(Default)]
pub struct SecretsState {
    #[cfg(any(target_os = "linux", all(test, unix)))]
    cache: Mutex<Option<HashMap<String, String>>>,
    #[cfg(not(target_os = "linux"))]
    _phantom: Mutex<()>,
}

#[cfg(any(target_os = "linux", all(test, unix)))]
pub(crate) fn key(service: &str, account: &str) -> String {
    format!("{}::{}", service, account)
}

#[cfg(target_os = "linux")]
fn store_path(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_local_data_dir().map_err(|e| e.to_string())?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("secrets.json"))
}

#[cfg(target_os = "linux")]
fn read_store(app: &AppHandle) -> Result<HashMap<String, String>, String> {
    read_store_at(&store_path(app)?)
}

#[cfg(any(target_os = "linux", all(test, unix)))]
pub(crate) fn read_store_at(path: &std::path::Path) -> Result<HashMap<String, String>, String> {
    if !path.exists() {
        return Ok(HashMap::new());
    }
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    serde_json::from_slice::<HashMap<String, String>>(&bytes).map_err(|e| e.to_string())
}

#[cfg(any(target_os = "linux", all(test, unix)))]
pub(crate) fn write_store_at(
    path: &std::path::Path,
    map: &HashMap<String, String>,
) -> Result<(), String> {
    use std::io::Write;

    let parent = path.parent().ok_or("secrets path has no parent")?;
    let bytes = serde_json::to_vec(map).map_err(|e| e.to_string())?;
    let mut tmp = tempfile::Builder::new()
        .prefix("secrets.json.")
        .tempfile_in(parent)
        .map_err(|e| e.to_string())?;
    tmp.write_all(&bytes).map_err(|e| e.to_string())?;
    tmp.as_file().sync_all().map_err(|e| e.to_string())?;
    tmp.persist(path).map_err(|e| e.error.to_string())?;
    fs::File::open(parent)
        .and_then(|dir| dir.sync_all())
        .map_err(|e| e.to_string())
}

#[cfg(any(target_os = "linux", all(test, unix)))]
fn mutate_store_at(
    state: &SecretsState,
    path: &std::path::Path,
    update: impl FnOnce(&mut HashMap<String, String>),
    persist: impl FnOnce(&std::path::Path, &HashMap<String, String>) -> Result<(), String>,
) -> Result<(), String> {
    let mut guard = state.cache.lock().map_err(|e| e.to_string())?;
    if guard.is_none() {
        *guard = Some(read_store_at(path)?);
    }
    let mut candidate = guard.as_ref().expect("cache initialized above").clone();
    update(&mut candidate);
    if let Err(error) = persist(path, &candidate) {
        // A rename can succeed before its directory sync fails.
        *guard = read_store_at(path).ok();
        return Err(error);
    }
    *guard = Some(candidate);
    Ok(())
}

#[cfg(target_os = "linux")]
fn with_store<F, R>(app: &AppHandle, state: &SecretsState, f: F) -> Result<R, String>
where
    F: FnOnce(&mut HashMap<String, String>) -> R,
{
    let mut guard = state.cache.lock().map_err(|e| e.to_string())?;
    if guard.is_none() {
        *guard = Some(read_store(app)?);
    }
    let map = guard.as_mut().expect("cache initialized above");
    Ok(f(map))
}

#[cfg(not(target_os = "linux"))]
fn entry(service: &str, account: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(service, account).map_err(|e| e.to_string())
}

// The keychain and the Linux file store both block (a locked keychain can wait
// on the user), so every command runs on the blocking pool.
fn blocking_secret<T: Send + 'static>(
    app: AppHandle,
    work: impl FnOnce(&AppHandle, &SecretsState) -> Result<T, String> + Send + 'static,
) -> impl std::future::Future<Output = Result<T, String>> {
    crate::modules::fs::blocking(move || {
        let state = app.state::<SecretsState>();
        work(&app, &state)
    })
}

#[tauri::command]
pub async fn secrets_get(
    app: AppHandle,
    service: String,
    account: String,
) -> Result<Option<String>, String> {
    public_service(&service, [account.as_str()])?;
    blocking_secret(app, move |app, state| {
        get_secret(app, state, &service, &account)
    })
    .await
}

fn get_secret(
    app: &AppHandle,
    state: &SecretsState,
    service: &str,
    account: &str,
) -> Result<Option<String>, String> {
    #[cfg(target_os = "linux")]
    {
        let key = key(service, account);
        with_store(app, state, |m| m.get(&key).cloned())
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (app, state);
        let e = entry(service, account)?;
        match e.get_password() {
            Ok(v) => Ok(Some(v)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(err.to_string()),
        }
    }
}

#[tauri::command]
pub async fn secrets_set(
    app: AppHandle,
    service: String,
    account: String,
    password: String,
) -> Result<(), String> {
    public_service(&service, [account.as_str()])?;
    blocking_secret(app, move |app, state| {
        set_secret(app, state, &service, &account, password)
    })
    .await
}

fn set_secret(
    app: &AppHandle,
    state: &SecretsState,
    service: &str,
    account: &str,
    password: String,
) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        let key = key(service, account);
        mutate_store_at(
            state,
            &store_path(app)?,
            |m| {
                m.insert(key, password);
            },
            write_store_at,
        )
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (app, state);
        let e = entry(service, account)?;
        e.set_password(&password).map_err(|e| e.to_string())
    }
}

#[tauri::command]
pub async fn secrets_delete(
    app: AppHandle,
    service: String,
    account: String,
) -> Result<(), String> {
    public_service(&service, [account.as_str()])?;
    blocking_secret(app, move |app, state| {
        delete_secret(app, state, &service, &account)
    })
    .await
}

fn delete_secret(
    app: &AppHandle,
    state: &SecretsState,
    service: &str,
    account: &str,
) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        let key = key(service, account);
        mutate_store_at(
            state,
            &store_path(app)?,
            |m| {
                m.remove(&key);
            },
            write_store_at,
        )
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (app, state);
        let e = entry(service, account)?;
        match e.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(err.to_string()),
        }
    }
}

pub(super) fn backup_ai_key(app: &AppHandle, account: &str) -> Result<Option<String>, String> {
    get_secret(app, &app.state::<SecretsState>(), "dok-ai", account)
}

pub(super) fn restore_ai_key(
    app: &AppHandle,
    account: &str,
    value: Option<&str>,
) -> Result<(), String> {
    let state = app.state::<SecretsState>();
    match value {
        Some(value) => set_secret(app, &state, "dok-ai", account, value.to_owned()),
        None => delete_secret(app, &state, "dok-ai", account),
    }
}

pub(super) fn write_ssh_credential(
    app: &AppHandle,
    id: &str,
    parts: &[&str],
) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        let state = app.state::<SecretsState>();
        mutate_store_at(
            &state,
            &store_path(app)?,
            |map| {
                for (index, part) in parts.iter().enumerate() {
                    map.insert(key(SSH_SERVICE, &format!("{id}.{index}")), (*part).into());
                }
            },
            write_store_at,
        )
    }
    #[cfg(target_os = "macos")]
    {
        let state = app.state::<SecretsState>();
        for (index, part) in parts.iter().enumerate() {
            set_secret(
                app,
                &state,
                SSH_SERVICE,
                &format!("{id}.{index}"),
                (*part).into(),
            )?;
        }
        Ok(())
    }
    #[cfg(windows)]
    {
        let _ = app;
        for (index, part) in parts.iter().enumerate() {
            ssh_windows_entry(id, index)?
                .set_password(part)
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }
}

pub(super) fn read_ssh_credential(
    app: &AppHandle,
    id: &str,
    part_count: usize,
) -> Result<String, String> {
    #[cfg(not(windows))]
    let state = app.state::<SecretsState>();
    #[cfg(windows)]
    let _ = app;
    let mut credential = String::new();
    for index in 0..part_count {
        #[cfg(not(windows))]
        let part = get_secret(app, &state, SSH_SERVICE, &format!("{id}.{index}"))?
            .ok_or("Missing SSH credential")?;
        #[cfg(windows)]
        let part = ssh_windows_entry(id, index)?
            .get_password()
            .map_err(|error| error.to_string())?;
        credential.push_str(&part);
    }
    Ok(credential)
}

pub(super) fn remove_ssh_credential(
    app: &AppHandle,
    id: &str,
    part_count: usize,
) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        let state = app.state::<SecretsState>();
        mutate_store_at(
            &state,
            &store_path(app)?,
            |map| {
                for index in 0..part_count {
                    map.remove(&key(SSH_SERVICE, &format!("{id}.{index}")));
                }
            },
            write_store_at,
        )
    }
    #[cfg(target_os = "macos")]
    {
        let state = app.state::<SecretsState>();
        let mut result = Ok(());
        for index in 0..part_count {
            if let Err(error) = delete_secret(app, &state, SSH_SERVICE, &format!("{id}.{index}")) {
                result = Err(error);
            }
        }
        result
    }
    #[cfg(windows)]
    {
        let _ = app;
        let mut result = Ok(());
        for index in 0..part_count {
            match ssh_windows_entry(id, index)?.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => {}
                Err(error) => result = Err(error.to_string()),
            }
        }
        result
    }
}

#[cfg(windows)]
fn ssh_windows_entry(id: &str, index: usize) -> Result<keyring::Entry, String> {
    // Generic Windows keyring targets contain a period between account and service.
    // Use an explicit target outside that namespace for write-only SSH credentials.
    let target = format!("DokSSH-{id}-{index}");
    keyring::Entry::new_with_target(&target, SSH_SERVICE, id).map_err(|error| error.to_string())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::MetadataExt;
    use tempfile::TempDir;

    #[test]
    fn failed_commit_keeps_the_last_committed_cache() {
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("secrets.json");
        let committed = HashMap::from([("saved".into(), "old".into())]);
        write_store_at(&path, &committed).unwrap();
        let state = SecretsState::default();
        let result = mutate_store_at(
            &state,
            &path,
            |map| {
                map.insert("new".into(), "value".into());
                map.remove("saved");
            },
            |_, _| Err("injected persistence failure".into()),
        );
        assert!(result.is_err());
        assert_eq!(state.cache.lock().unwrap().as_ref(), Some(&committed));
        assert_eq!(read_store_at(&path).unwrap(), committed);
    }

    #[test]
    fn failure_after_rename_cannot_restore_a_stale_snapshot() {
        for delete in [false, true] {
            let tmp = TempDir::new().unwrap();
            let path = tmp.path().join("secrets.json");
            write_store_at(&path, &HashMap::from([("saved".into(), "old".into())])).unwrap();
            let state = SecretsState::default();
            let result = mutate_store_at(
                &state,
                &path,
                |map| {
                    if delete {
                        map.remove("saved");
                    } else {
                        map.insert("saved".into(), "new".into());
                    }
                },
                |path, candidate| {
                    write_store_at(path, candidate)?;
                    Err("injected directory sync failure after rename".into())
                },
            );
            assert!(result.is_err());
            mutate_store_at(
                &state,
                &path,
                |map| {
                    map.insert("other".into(), "value".into());
                },
                write_store_at,
            )
            .unwrap();
            let disk = read_store_at(&path).unwrap();
            assert_eq!(
                disk.get("saved").map(String::as_str),
                if delete { None } else { Some("new") }
            );
            assert_eq!(disk.get("other").map(String::as_str), Some("value"));
            assert_eq!(state.cache.lock().unwrap().as_ref(), Some(&disk));
        }
    }

    #[test]
    fn concurrent_mutations_commit_in_order_and_survive_reload() {
        for delete in [false, true] {
            let tmp = TempDir::new().unwrap();
            let path = tmp.path().join("secrets.json");
            write_store_at(&path, &HashMap::from([("b".into(), "old".into())])).unwrap();
            let state = SecretsState::default();
            let (entered_tx, entered_rx) = std::sync::mpsc::channel();
            let (release_tx, release_rx) = std::sync::mpsc::channel();
            let (second_tx, second_rx) = std::sync::mpsc::channel();
            std::thread::scope(|scope| {
                let state = &state;
                let path = &path;
                let first = scope.spawn(move || {
                    mutate_store_at(
                        state,
                        path,
                        |map| {
                            map.insert("a".into(), "first".into());
                        },
                        |path, map| {
                            assert!(
                                state.cache.try_lock().is_err(),
                                "commit must own the transaction lock"
                            );
                            entered_tx.send(()).unwrap();
                            release_rx.recv().unwrap();
                            write_store_at(path, map)
                        },
                    )
                });
                entered_rx.recv().unwrap();
                let second = scope.spawn(move || {
                    second_tx.send(()).unwrap();
                    mutate_store_at(
                        state,
                        path,
                        |map| {
                            if delete {
                                map.remove("b");
                            } else {
                                map.insert("b".into(), "second".into());
                            }
                        },
                        write_store_at,
                    )
                });
                second_rx.recv().unwrap();
                release_tx.send(()).unwrap();
                first.join().unwrap().unwrap();
                second.join().unwrap().unwrap();
            });
            let disk = read_store_at(&path).unwrap();
            assert_eq!(disk.get("a").map(String::as_str), Some("first"));
            assert_eq!(
                disk.get("b").map(String::as_str),
                if delete { None } else { Some("second") }
            );
            assert_eq!(state.cache.lock().unwrap().as_ref(), Some(&disk));
        }
    }

    #[test]
    fn failed_rename_leaves_no_staging_file() {
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("secrets.json");
        fs::create_dir(&path).unwrap();
        assert!(write_store_at(&path, &HashMap::new()).is_err());
        assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 1);
    }

    #[test]
    fn key_format_is_service_double_colon_account() {
        assert_eq!(key("openai", "alice"), "openai::alice");
        assert_eq!(key("", ""), "::");
    }

    #[test]
    fn read_store_at_missing_path_is_empty() {
        let tmp = TempDir::new().unwrap();
        let p = tmp.path().join("nope.json");
        let map = read_store_at(&p).unwrap();
        assert!(map.is_empty());
    }

    #[test]
    fn write_then_read_roundtrip() {
        let tmp = TempDir::new().unwrap();
        let p = tmp.path().join("secrets.json");
        let mut m = HashMap::new();
        m.insert(key("svc", "alice"), "p1".into());
        m.insert(key("svc", "bob"), "p2".into());

        write_store_at(&p, &m).unwrap();
        let loaded = read_store_at(&p).unwrap();
        assert_eq!(loaded, m);
    }

    #[test]
    fn write_uses_mode_0600() {
        let tmp = TempDir::new().unwrap();
        let p = tmp.path().join("secrets.json");
        write_store_at(&p, &HashMap::new()).unwrap();

        let mode = fs::metadata(&p).unwrap().mode() & 0o777;
        assert_eq!(mode, 0o600, "secrets file must be user-only readable");
    }

    #[test]
    fn write_does_not_leave_tmp_file_on_success() {
        let tmp = TempDir::new().unwrap();
        let p = tmp.path().join("secrets.json");
        write_store_at(&p, &HashMap::new()).unwrap();

        let tmp_path = p.with_extension("json.tmp");
        assert!(
            !tmp_path.exists(),
            "tmp file must be renamed away on success"
        );
    }

    #[test]
    fn write_overwrites_existing_atomically() {
        let tmp = TempDir::new().unwrap();
        let p = tmp.path().join("secrets.json");

        let mut first = HashMap::new();
        first.insert("a".into(), "1".into());
        write_store_at(&p, &first).unwrap();

        let mut second = HashMap::new();
        second.insert("b".into(), "2".into());
        write_store_at(&p, &second).unwrap();

        let loaded = read_store_at(&p).unwrap();
        assert_eq!(loaded, second);
        assert!(!loaded.contains_key("a"));
    }

    #[test]
    fn read_store_at_garbage_file_errors() {
        let tmp = TempDir::new().unwrap();
        let p = tmp.path().join("secrets.json");
        fs::write(&p, b"not json").unwrap();
        assert!(read_store_at(&p).is_err());
    }
}

/// Batch read — single IPC roundtrip for the cold-boot fan-out.
#[tauri::command]
pub async fn secrets_get_all(
    app: AppHandle,
    service: String,
    accounts: Vec<String>,
) -> Result<Vec<Option<String>>, String> {
    public_service(&service, accounts.iter().map(String::as_str))?;
    blocking_secret(app, move |app, state| {
        get_all_secrets(app, state, &service, accounts)
    })
    .await
}

fn get_all_secrets(
    app: &AppHandle,
    state: &SecretsState,
    service: &str,
    accounts: Vec<String>,
) -> Result<Vec<Option<String>>, String> {
    #[cfg(target_os = "linux")]
    {
        with_store(app, state, |m| {
            accounts
                .iter()
                .map(|a| m.get(&key(service, a)).cloned())
                .collect()
        })
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (app, state);
        Ok(accounts
            .into_iter()
            .map(|a| {
                keyring::Entry::new(service, &a)
                    .ok()
                    .and_then(|e| e.get_password().ok())
            })
            .collect())
    }
}
