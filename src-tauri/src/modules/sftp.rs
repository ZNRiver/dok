// Added for Dok. Licensed under Apache-2.0.
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use russh_sftp::client::{Config, SftpSession};
use serde::Serialize;
use tauri::{ipc::JavaScriptChannelId, AppHandle, Manager, State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;
use tokio::io::{join, AsyncReadExt};
use tokio::sync::{oneshot, watch};

use super::sftp_files::{self, remote_path, Change, Directory, TextFile};

#[derive(Default)]
pub struct SftpState(Mutex<Option<(String, Arc<Connection>)>>);

struct Connection {
    client: OnceLock<SftpSession>,
    closed: watch::Sender<bool>,
    operation: tokio::sync::Mutex<()>,
}

impl Connection {
    fn client(&self) -> Result<&SftpSession, String> {
        if *self.closed.borrow() {
            return Err("SFTP connection closed. Reconnect to the server.".into());
        }
        self.client
            .get()
            .ok_or_else(|| "SFTP is still connecting.".into())
    }
}

impl SftpState {
    pub fn close_all(&self) {
        if let Some((_, connection)) = self.0.lock().unwrap().take() {
            connection.closed.send_replace(true);
        }
    }

    fn close(&self, id: &str) {
        let mut active = self.0.lock().unwrap();
        if active.as_ref().is_some_and(|(current, _)| current == id) {
            if let Some((_, connection)) = active.take() {
                connection.closed.send_replace(true);
            }
        }
    }

    fn connect(&self, id: String) -> Result<Arc<Connection>, String> {
        if id.len() != 32 || !id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err("Invalid SFTP session ID.".into());
        }
        let connection = Arc::new(Connection {
            client: OnceLock::new(),
            closed: watch::channel(false).0,
            operation: tokio::sync::Mutex::new(()),
        });
        let mut active = self.0.lock().unwrap();
        if active.as_ref().is_some_and(|(current, _)| *current == id) {
            return Err("This SFTP session is already open.".into());
        }
        if let Some((_, old)) = active.replace((id, connection.clone())) {
            old.closed.send_replace(true);
        }
        Ok(connection)
    }

    fn get(&self, id: &str) -> Result<Arc<Connection>, String> {
        self.0
            .lock()
            .unwrap()
            .as_ref()
            .filter(|(current, _)| current == id)
            .map(|(_, connection)| connection.clone())
            .ok_or_else(|| "SFTP connection closed. Reconnect to the server.".into())
    }
}

fn main_window(window: &WebviewWindow) -> Result<(), String> {
    if window.label() != "main" {
        return Err("Open SFTP from the main Dok window.".into());
    }
    Ok(())
}

#[tauri::command]
pub async fn sftp_connect(
    app: AppHandle,
    window: WebviewWindow,
    webview: tauri::Webview,
    state: State<'_, SftpState>,
    session: String,
    profile_id: String,
    prompts: JavaScriptChannelId,
) -> Result<Directory, String> {
    main_window(&window)?;
    let connection = state.connect(session.clone())?;
    let events = prompts.channel_on(webview);
    let result = connect(app, profile_id, events, connection).await;
    if result.is_err() {
        state.close(&session);
    }
    result
}

async fn connect(
    app: AppHandle,
    profile_id: String,
    events: tauri::ipc::Channel<super::ssh_transport::PromptEvent>,
    connection: Arc<Connection>,
) -> Result<Directory, String> {
    let (mut command, authentication) = tauri::async_runtime::spawn_blocking(move || {
        super::ssh_transport::prepare_sftp(&app, &profile_id, events)
    })
    .await
    .map_err(|error| error.to_string())??;
    if *connection.closed.borrow() {
        return Err("SFTP connection closed.".into());
    }
    let mut child = command.spawn().map_err(|error| error.to_string())?;
    let stdin = child
        .stdin
        .take()
        .ok_or("OpenSSH failed to open its SFTP input.")?;
    let stdout = child
        .stdout
        .take()
        .ok_or("OpenSSH failed to open its SFTP output.")?;
    let mut stderr = child
        .stderr
        .take()
        .ok_or("OpenSSH failed to open its diagnostics pipe.")?;
    let diagnostics = Arc::new(Mutex::new(Vec::new()));
    let output = diagnostics.clone();
    tauri::async_runtime::spawn(async move {
        let mut chunk = [0; 1024];
        while let Ok(count @ 1..) = stderr.read(&mut chunk).await {
            let mut log = output.lock().unwrap();
            log.extend_from_slice(&chunk[..count]);
            let excess = log.len().saturating_sub(4096);
            log.drain(..excess);
        }
    });
    let config = Config {
        request_timeout_secs: 185,
        ..Config::default()
    };
    let mut stop = connection.closed.subscribe();
    let client = tokio::select! {
        _ = stop.wait_for(|closed| *closed) => return Err("SFTP connection closed.".into()),
        result = SftpSession::new_with_config(join(stdout, stdin), config) => result,
    }
    .map_err(|error| {
        let log = diagnostics.lock().unwrap();
        if log.is_empty() {
            format!("Could not start SFTP. {error}")
        } else {
            String::from_utf8_lossy(&log).trim().to_owned()
        }
    })?;
    client.set_timeout(30);
    connection
        .client
        .set(client)
        .map_err(|_| "SFTP was already initialized.")?;
    let lifetime = connection.clone();
    tauri::async_runtime::spawn(async move {
        let disconnected = tokio::select! {
            _ = stop.wait_for(|closed| *closed) => true,
            _ = child.wait() => false,
        };
        if disconnected {
            let _idle =
                tokio::time::timeout(Duration::from_secs(5), lifetime.operation.lock()).await;
            let _ = child.kill().await;
        }
        lifetime.closed.send_replace(true);
        drop(authentication);
    });
    let _operation = connection.operation.lock().await;
    sftp_files::directory(connection.client()?, ".".into()).await
}

#[tauri::command]
pub fn sftp_close(
    window: WebviewWindow,
    state: State<'_, SftpState>,
    session: String,
) -> Result<(), String> {
    main_window(&window)?;
    state.close(&session);
    Ok(())
}

#[tauri::command]
pub async fn sftp_list(
    window: WebviewWindow,
    state: State<'_, SftpState>,
    session: String,
    path: Vec<u8>,
) -> Result<Directory, String> {
    main_window(&window)?;
    let path = remote_path(path)?;
    let connection = state.get(&session)?;
    let _operation = connection.operation.lock().await;
    sftp_files::directory(connection.client()?, path).await
}

#[tauri::command]
pub async fn sftp_change(
    window: WebviewWindow,
    state: State<'_, SftpState>,
    session: String,
    change: Change,
) -> Result<(), String> {
    main_window(&window)?;
    let connection = state.get(&session)?;
    let _operation = connection.operation.lock().await;
    sftp_files::change(connection.client()?, change).await
}

#[tauri::command]
pub async fn sftp_open_text(
    window: WebviewWindow,
    state: State<'_, SftpState>,
    session: String,
    path: Vec<u8>,
) -> Result<TextFile, String> {
    main_window(&window)?;
    let path = remote_path(path)?;
    let connection = state.get(&session)?;
    let _operation = connection.operation.lock().await;
    sftp_files::open_text(connection.client()?, path).await
}

#[tauri::command]
pub async fn sftp_save_text(
    window: WebviewWindow,
    state: State<'_, SftpState>,
    session: String,
    path: Vec<u8>,
    revision: String,
    text: String,
) -> Result<TextFile, String> {
    main_window(&window)?;
    let path = remote_path(path)?;
    let connection = state.get(&session)?;
    let _operation = connection.operation.lock().await;
    sftp_files::save_text(
        connection.client()?,
        path,
        &revision,
        text,
        connection.closed.subscribe(),
    )
    .await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UploadProgress {
    name: String,
    file_number: usize,
    file_count: usize,
    bytes_written: u64,
    total_bytes: u64,
    complete: bool,
}

#[tauri::command]
pub async fn sftp_upload(
    window: WebviewWindow,
    webview: tauri::Webview,
    state: State<'_, SftpState>,
    session: String,
    directory: Vec<u8>,
    dropped_files: Option<Vec<PathBuf>>,
    progress: JavaScriptChannelId,
) -> Result<bool, String> {
    main_window(&window)?;
    let progress = progress.channel_on(webview);
    let directory = remote_path(directory)?;
    let connection = state.get(&session)?;
    connection.client()?;
    let files = if let Some(files) = dropped_files {
        // Tauri grants native drops to this scope before notifying the webview.
        let scope = window.asset_protocol_scope();
        if files
            .iter()
            .any(|path| !path.is_absolute() || !scope.is_allowed(path))
        {
            return Err("Drop local files onto the SFTP panel to upload them.".into());
        }
        files
    } else {
        let (send, receive) = oneshot::channel();
        window
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("Upload to SFTP server")
            .pick_file(move |path| {
                let _ = send.send(path);
            });
        let Some(local) = receive.await.map_err(|_| "The file picker closed.")? else {
            return Ok(false);
        };
        vec![local.into_path().map_err(|error| error.to_string())?]
    };
    let file_count = files.len();
    if file_count == 0 {
        return Ok(false);
    }
    let _operation = connection.operation.lock().await;
    for (index, local) in files.iter().enumerate() {
        sftp_files::upload(
            connection.client()?,
            directory.clone(),
            local,
            connection.closed.subscribe(),
            |name, bytes_written, total_bytes, complete| {
                let _ = progress.send(UploadProgress {
                    name: name.to_owned(),
                    file_number: index + 1,
                    file_count,
                    bytes_written,
                    total_bytes,
                    complete,
                });
            },
        )
        .await
        .map_err(|error| {
            format!(
                "{}: {error}",
                local.file_name().unwrap_or_default().to_string_lossy()
            )
        })?;
    }
    Ok(true)
}

#[tauri::command]
pub async fn sftp_download(
    window: WebviewWindow,
    state: State<'_, SftpState>,
    session: String,
    path: Vec<u8>,
) -> Result<bool, String> {
    main_window(&window)?;
    let path = remote_path(path)?;
    let connection = state.get(&session)?;
    connection.client()?;
    let (send, receive) = oneshot::channel();
    window
        .dialog()
        .file()
        .set_parent(&window)
        .set_title("Save file from SFTP server")
        .set_file_name(sftp_files::filename_hint(&path))
        .save_file(move |path| {
            let _ = send.send(path);
        });
    let Some(local) = receive.await.map_err(|_| "The file picker closed.")? else {
        return Ok(false);
    };
    let local = local.into_path().map_err(|error| error.to_string())?;
    let _operation = connection.operation.lock().await;
    sftp_files::download(
        connection.client()?,
        path,
        &local,
        connection.closed.subscribe(),
    )
    .await?;
    Ok(true)
}
