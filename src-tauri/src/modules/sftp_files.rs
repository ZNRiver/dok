// Added for Dok. Licensed under Apache-2.0.
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::time::{Duration, Instant};

use russh_sftp::client::SftpSession;
use russh_sftp::protocol::{FileAttributes, FileType, OpenFlags, SftpString};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::sync::watch;

const MAX_PATH_BYTES: usize = 4096;
const MAX_TEXT_BYTES: usize = 2 * 1024 * 1024;
const MAX_ENTRIES: usize = 10_000;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Directory {
    path: Vec<u8>,
    display_path: String,
    parent: Vec<u8>,
    entries: Vec<Entry>,
    truncated: bool,
}

#[derive(Serialize)]
struct Entry {
    path: Vec<u8>,
    name: String,
    kind: &'static str,
    size: Option<u64>,
}

#[derive(Serialize)]
pub struct TextFile {
    text: String,
    revision: String,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Change {
    CreateDirectory { directory: Vec<u8>, name: String },
    CreateFile { directory: Vec<u8>, name: String },
    Rename { path: Vec<u8>, name: String },
    Delete { path: Vec<u8> },
}

pub fn remote_path(bytes: Vec<u8>) -> Result<SftpString, String> {
    if bytes.is_empty() || bytes.len() > MAX_PATH_BYTES || bytes.contains(&0) {
        return Err("Invalid remote path.".into());
    }
    Ok(bytes.into())
}

fn valid_name(name: &[u8]) -> bool {
    !name.is_empty()
        && name != b"."
        && name != b".."
        && !name.contains(&0)
        && !name.contains(&b'/')
        && !name.contains(&b'\\')
}

fn child_path(parent: &SftpString, name: &[u8]) -> Result<SftpString, String> {
    if !valid_name(name) {
        return Err("Enter a single file or folder name.".into());
    }
    remote_path(parent.join(name).into_bytes())
}

fn parent_path(path: &SftpString) -> SftpString {
    match path.as_bytes().iter().rposition(|byte| *byte == b'/') {
        Some(index) => SftpString::from(&path.as_bytes()[..=index]),
        None => ".".into(),
    }
}

pub fn filename_hint(path: &SftpString) -> String {
    let raw = path
        .as_bytes()
        .rsplit(|b| *b == b'/')
        .next()
        .unwrap_or_default();
    let filename = String::from_utf8_lossy(raw)
        .replace(|c: char| c.is_control() || "\\/:*?\"<>|".contains(c), "_");
    let trimmed = filename.trim_matches(['.', ' ']);
    if trimmed.is_empty() {
        "download".into()
    } else {
        trimmed.into()
    }
}

pub async fn directory(sftp: &SftpSession, requested: SftpString) -> Result<Directory, String> {
    let path = sftp.canonicalize(requested).await.map_err(remote_error)?;
    let parent = path.join("..").into_bytes();
    let display_path = path.to_string_lossy().into_owned();
    let listing = tokio::time::timeout(Duration::from_secs(45), sftp.read_dir(path.clone()))
        .await
        .map_err(|_| "Listing the remote folder timed out.")?
        .map_err(remote_error)?;
    let mut entries = Vec::new();
    let mut truncated = false;
    for item in listing {
        let name = item.file_name();
        if !valid_name(name.as_bytes()) {
            continue;
        }
        if entries.len() == MAX_ENTRIES {
            truncated = true;
            break;
        }
        let path = item.path().into_bytes();
        if path.len() > MAX_PATH_BYTES {
            continue;
        }
        let (kind, size) = match item.file_type() {
            FileType::Dir => ("directory", None),
            FileType::File => ("file", item.metadata().size),
            FileType::Symlink => ("link", None),
            _ => ("other", None),
        };
        entries.push(Entry {
            path,
            name: name.to_string_lossy().into_owned(),
            kind,
            size,
        });
    }
    entries.sort_by_cached_key(|entry| (entry.kind != "directory", entry.name.to_lowercase()));
    Ok(Directory {
        path: path.into_bytes(),
        display_path,
        parent,
        entries,
        truncated,
    })
}

pub async fn change(sftp: &SftpSession, change: Change) -> Result<(), String> {
    match change {
        Change::CreateDirectory { directory, name } => {
            let path = child_path(&remote_path(directory)?, name.as_bytes())?;
            sftp.create_dir(path).await.map_err(remote_error)
        }
        Change::CreateFile { directory, name } => {
            let path = child_path(&remote_path(directory)?, name.as_bytes())?;
            sftp.open_with_flags(
                path,
                OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::EXCLUDE,
            )
            .await
            .map_err(remote_error)?
            .close()
            .await
            .map_err(remote_error)
        }
        Change::Rename { path, name } => {
            let path = remote_path(path)?;
            let target = child_path(&parent_path(&path), name.as_bytes())?;
            if path == target {
                return Ok(());
            }
            sftp.rename(path, target).await.map_err(remote_error)
        }
        Change::Delete { path } => {
            let path = remote_path(path)?;
            let metadata = sftp
                .symlink_metadata(path.clone())
                .await
                .map_err(remote_error)?;
            if metadata.file_type().is_dir() {
                sftp.remove_dir(path).await.map_err(remote_error)
            } else {
                sftp.remove_file(path).await.map_err(remote_error)
            }
        }
    }
}

async fn read_text(
    sftp: &SftpSession,
    path: &SftpString,
) -> Result<(String, FileAttributes), String> {
    let metadata = sftp
        .symlink_metadata(path.clone())
        .await
        .map_err(remote_error)?;
    if !metadata.file_type().is_file() {
        return Err("Select a regular file to edit.".into());
    }
    if metadata
        .size
        .is_some_and(|size| size > MAX_TEXT_BYTES as u64)
    {
        return Err("The editor supports UTF-8 text files up to 2 MB.".into());
    }
    let mut file = sftp.open(path.clone()).await.map_err(remote_error)?;
    let mut bytes = Vec::new();
    (&mut file)
        .take((MAX_TEXT_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .await
        .map_err(remote_error)?;
    file.close().await.map_err(remote_error)?;
    if bytes.len() > MAX_TEXT_BYTES || bytes.contains(&0) {
        return Err("The editor supports UTF-8 text files up to 2 MB.".into());
    }
    let text = String::from_utf8(bytes).map_err(|_| "The file is not UTF-8 text.")?;
    Ok((text, metadata))
}

fn revision(text: &str) -> String {
    let mut hash = DefaultHasher::new();
    text.hash(&mut hash);
    format!("{:016x}", hash.finish())
}

pub async fn open_text(sftp: &SftpSession, path: SftpString) -> Result<TextFile, String> {
    let (text, _) = read_text(sftp, &path).await?;
    Ok(TextFile {
        revision: revision(&text),
        text,
    })
}

fn editable_content(old: &str, incoming: String) -> String {
    if old.contains("\r\n")
        && old.bytes().enumerate().all(|(index, byte)| {
            byte != b'\n'
                || index
                    .checked_sub(1)
                    .is_some_and(|prev| old.as_bytes()[prev] == b'\r')
        })
    {
        return incoming.replace("\r\n", "\n").replace('\n', "\r\n");
    }
    incoming
}

pub async fn save_text(
    sftp: &SftpSession,
    path: SftpString,
    expected: &str,
    text: String,
    stop: watch::Receiver<bool>,
) -> Result<TextFile, String> {
    if text.len() > MAX_TEXT_BYTES || text.contains('\0') {
        return Err("The editor supports UTF-8 text files up to 2 MB.".into());
    }
    let (old, metadata) = read_text(sftp, &path).await?;
    if revision(&old) != expected {
        return Err("The remote file changed. Reopen it before saving.".into());
    }
    let text = editable_content(&old, text);
    if text.len() > MAX_TEXT_BYTES {
        return Err("The editor supports UTF-8 text files up to 2 MB.".into());
    }
    if text != old {
        let staged = stage_file(sftp, &path, text.as_bytes(), stop.clone(), |_| {}).await?;
        let result: Result<(), String> = async {
            if let Some(mode) = metadata.permissions {
                let mut attrs = FileAttributes::empty();
                attrs.permissions = Some(mode & 0o777);
                sftp.set_metadata(staged.clone(), attrs)
                    .await
                    .map_err(remote_error)?;
            }
            // Recheck after staging, since another client could edit while
            // the new content is being written.
            if read_text(sftp, &path).await?.0 != old {
                return Err("The remote file changed. Reopen it before saving.".into());
            }
            if *stop.borrow() {
                return Err("SFTP connection closed.".into());
            }
            match sftp
                .posix_rename(staged.clone(), path)
                .await
                .map_err(remote_error)?
            {
                true => Ok(()),
                false => {
                    Err("This server does not support safe replacement of an existing file.".into())
                }
            }
        }
        .await;
        if result.is_err() {
            let _ = sftp.remove_file(staged).await;
        }
        result?;
    }
    Ok(TextFile {
        revision: revision(&text),
        text,
    })
}

pub async fn upload(
    sftp: &SftpSession,
    directory: SftpString,
    local: &Path,
    stop: watch::Receiver<bool>,
    mut on_progress: impl FnMut(&str, u64, u64, bool),
) -> Result<(), String> {
    let name = local
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("Invalid upload filename.")?;
    let target = child_path(&directory, name.as_bytes())?;
    if !tokio::fs::metadata(local)
        .await
        .map_err(remote_error)?
        .is_file()
    {
        return Err("Select a regular file to upload.".into());
    }
    let mut input = tokio::fs::File::open(local).await.map_err(remote_error)?;
    let metadata = input.metadata().await.map_err(remote_error)?;
    if !metadata.is_file() {
        return Err("Select a regular file to upload.".into());
    }
    let total = metadata.len();
    let mut last_update = Instant::now();
    let mut written = 0;
    on_progress(name, written, total, false);
    let staged = stage_file(sftp, &target, &mut input, stop.clone(), |bytes| {
        written = bytes;
        if last_update.elapsed() >= Duration::from_millis(100) {
            on_progress(name, written, total, false);
            last_update = Instant::now();
        }
    })
    .await?;
    let result = if *stop.borrow() {
        Err("SFTP connection closed.".into())
    } else {
        sftp.rename(staged.clone(), target)
            .await
            .map_err(remote_error)
    };
    if result.is_err() {
        let _ = sftp.remove_file(staged).await;
    }
    result?;
    on_progress(name, written, total, true);
    Ok(())
}

async fn stage_file(
    sftp: &SftpSession,
    target: &SftpString,
    mut input: impl AsyncRead + Unpin,
    mut stop: watch::Receiver<bool>,
    mut on_progress: impl FnMut(u64),
) -> Result<SftpString, String> {
    let mut random = [0; 16];
    getrandom::fill(&mut random).map_err(|_| "Could not create a temporary remote file.")?;
    let name = format!(".dok-sftp-{:032x}.tmp", u128::from_be_bytes(random));
    let path = child_path(&parent_path(target), name.as_bytes())?;
    let mut attrs = FileAttributes::empty();
    attrs.permissions = Some(0o600);
    let mut output = sftp
        .open_with_flags_and_attributes(
            path.clone(),
            OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::EXCLUDE,
            attrs,
        )
        .await
        .map_err(remote_error)?;
    let result: Result<(), String> = tokio::select! {
        _ = stop.wait_for(|closed| *closed) => Err("SFTP connection closed.".into()),
        result = async {
            let mut buffer = vec![0; 64 * 1024];
            let mut written = 0;
            loop {
                let count = input.read(&mut buffer).await.map_err(remote_error)?;
                if count == 0 {
                    break;
                }
                output.write_all(&buffer[..count]).await.map_err(remote_error)?;
                written += count as u64;
                on_progress(written);
            }
            output.flush().await.map_err(remote_error)
        } => result,
    };
    let closed = output.close().await.map_err(remote_error);
    if let Err(error) = result.and(closed) {
        let _ = sftp.remove_file(path).await;
        return Err(error);
    }
    Ok(path)
}

pub async fn download(
    sftp: &SftpSession,
    path: SftpString,
    local: &Path,
    mut stop: watch::Receiver<bool>,
) -> Result<(), String> {
    if !sftp
        .metadata(path.clone())
        .await
        .map_err(remote_error)?
        .file_type()
        .is_file()
    {
        return Err("Select a regular file to download.".into());
    }
    let mut input = sftp.open(path).await.map_err(remote_error)?;
    let parent = local.parent().ok_or("Choose a destination folder.")?;
    let pending = tempfile::NamedTempFile::new_in(parent).map_err(remote_error)?;
    let mut output = tokio::fs::File::from_std(pending.reopen().map_err(remote_error)?);
    tokio::select! {
        _ = stop.wait_for(|closed| *closed) => return Err("SFTP connection closed.".into()),
        result = tokio::io::copy(&mut input, &mut output) => result.map_err(remote_error)?,
    };
    input.close().await.map_err(remote_error)?;
    output.flush().await.map_err(remote_error)?;
    output.sync_all().await.map_err(remote_error)?;
    drop(output);
    if *stop.borrow() {
        return Err("SFTP connection closed.".into());
    }
    pending.persist(local).map_err(remote_error)?;
    Ok(())
}

fn remote_error(error: impl std::fmt::Display) -> String {
    error.to_string()
}

#[cfg(test)]
mod tests;
