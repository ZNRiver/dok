// Added for Dok. Licensed under Apache-2.0.
mod data;
mod format;

use std::path::PathBuf;
use std::sync::Mutex;

use serde::Serialize;
use tauri::{AppHandle, Manager, WebviewWindow};
use tauri_plugin_dialog::{DialogExt, FilePath};
use tokio::sync::oneshot;
use zeroize::Zeroizing;

use super::fs::blocking;
use data::{BrowserData, Payload, Summary};

#[derive(Default)]
pub struct BackupState(Mutex<Option<Pending>>);

impl BackupState {
    pub fn clear(&self) {
        *self.0.lock().unwrap() = None;
    }
}

enum Pending {
    Locked(Vec<u8>),
    Ready(Payload),
}

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum Selection {
    Locked,
    Ready { summary: Summary },
}

fn settings_window(window: &WebviewWindow) -> Result<(), String> {
    if window.label() != "settings" {
        return Err("Open Backup from Dok Settings.".into());
    }
    Ok(())
}

async fn selected_file(
    receiver: oneshot::Receiver<Option<FilePath>>,
) -> Result<Option<PathBuf>, String> {
    receiver
        .await
        .map_err(|_| "The file dialog closed.")?
        .map(|path| path.into_path().map_err(|error| error.to_string()))
        .transpose()
}

#[tauri::command]
pub async fn backup_export(
    app: AppHandle,
    window: WebviewWindow,
    password: Option<String>,
    browser: BrowserData,
) -> Result<bool, String> {
    settings_window(&window)?;
    let password = password.map(Zeroizing::new);
    if password
        .as_ref()
        .is_some_and(|password| password.chars().count() < 8 || password.len() > 1024)
    {
        return Err("Choose a password with at least 8 characters and at most 1 KB.".into());
    }
    let (send, receive) = oneshot::channel();
    window
        .dialog()
        .file()
        .set_parent(&window)
        .set_title("Export Dok backup")
        .add_filter("Dok backup", &["dok-backup"])
        .set_file_name("Dok-settings.dok-backup")
        .save_file(move |path| {
            let _ = send.send(path);
        });
    let Some(path) = selected_file(receive).await? else {
        return Ok(false);
    };
    blocking(move || {
        let payload = Payload::collect(&app, browser, password.is_some())?;
        let json = Zeroizing::new(
            serde_json::to_vec(&payload).map_err(|_| "Could not encode Dok settings.")?,
        );
        let file = format::encode(&json, password.as_ref().map(|password| password.as_str()))?;
        data::write_file(&path, &file).map_err(|error| error.to_string())?;
        Ok(true)
    })
    .await
}

#[tauri::command]
pub async fn backup_choose(
    app: AppHandle,
    window: WebviewWindow,
) -> Result<Option<Selection>, String> {
    settings_window(&window)?;
    let (send, receive) = oneshot::channel();
    window
        .dialog()
        .file()
        .set_parent(&window)
        .set_title("Import Dok backup")
        .add_filter("Dok backup", &["dok-backup"])
        .pick_file(move |path| {
            let _ = send.send(path);
        });
    let Some(path) = selected_file(receive).await? else {
        return Ok(None);
    };
    blocking(move || {
        let bytes =
            data::read_limited(&path, format::MAX_FILE).map_err(|error| error.to_string())?;
        let (pending, selection) = if format::is_encrypted(&bytes)? {
            (Pending::Locked(bytes), Selection::Locked)
        } else {
            let payload = Payload::parse(&format::decode(&bytes, None)?, false)?;
            let summary = payload.summary();
            (Pending::Ready(payload), Selection::Ready { summary })
        };
        *app.state::<BackupState>().0.lock().unwrap() = Some(pending);
        Ok(Some(selection))
    })
    .await
}

#[tauri::command]
pub async fn backup_unlock(
    app: AppHandle,
    window: WebviewWindow,
    password: String,
) -> Result<Summary, String> {
    settings_window(&window)?;
    let password = Zeroizing::new(password);
    blocking(move || {
        let state = app.state::<BackupState>();
        let mut pending = state.0.lock().unwrap();
        let Some(Pending::Locked(bytes)) = pending.as_ref() else {
            return Err("Choose an encrypted backup first.".into());
        };
        let json = format::decode(bytes, Some(&password))?;
        let payload = Payload::parse(&json, true)?;
        let summary = payload.summary();
        *pending = Some(Pending::Ready(payload));
        Ok(summary)
    })
    .await
}

#[tauri::command]
pub async fn backup_browser_data(
    app: AppHandle,
    window: WebviewWindow,
) -> Result<BrowserData, String> {
    settings_window(&window)?;
    blocking(move || {
        let state = app.state::<BackupState>();
        let pending = state.0.lock().unwrap();
        match pending.as_ref() {
            Some(Pending::Ready(payload)) => Ok(payload.browser.clone()),
            _ => Err("Open the backup to preview it first.".into()),
        }
    })
    .await
}

#[tauri::command]
pub async fn backup_restore(app: AppHandle, window: WebviewWindow) -> Result<(), String> {
    settings_window(&window)?;
    blocking(move || {
        let state = app.state::<BackupState>();
        let mut pending = state.0.lock().unwrap();
        let Some(Pending::Ready(payload)) = pending.as_ref() else {
            return Err("Open the backup to preview it first.".into());
        };
        payload.restore(&app)?;
        *pending = None;
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn backup_cancel(app: AppHandle, window: WebviewWindow) -> Result<(), String> {
    settings_window(&window)?;
    blocking(move || {
        app.state::<BackupState>().clear();
        Ok(())
    })
    .await
}
