// Added for Dok. Licensed under Apache-2.0.
use std::collections::{BTreeMap, HashMap};

use russh_sftp::extensions::POSIX_RENAME;
use russh_sftp::protocol::{
    Attrs, Data, File, Handle, Name, Packet, SftpHandle, Status, StatusCode, Version,
};
use russh_sftp::server::{self, Handler};

use super::*;

#[derive(Default)]
struct Files {
    data: BTreeMap<Vec<u8>, (Vec<u8>, u32)>,
    listed: bool,
}

fn ok(id: u32) -> Status {
    Status {
        id,
        status_code: StatusCode::Ok,
        error_message: String::new(),
        language_tag: String::new(),
    }
}

impl Files {
    fn attrs(&self, path: &[u8]) -> Result<FileAttributes, StatusCode> {
        let (data, mode) = self.data.get(path).ok_or(StatusCode::NoSuchFile)?;
        Ok(FileAttributes {
            size: Some(data.len() as u64),
            permissions: Some(0o100000 | mode),
            ..FileAttributes::empty()
        })
    }

    fn replace(&mut self, old: SftpString, new: SftpString) -> Result<(), StatusCode> {
        let file = self
            .data
            .remove(old.as_bytes())
            .ok_or(StatusCode::NoSuchFile)?;
        self.data.insert(new.into_bytes(), file);
        Ok(())
    }
}

impl Handler for Files {
    type Error = StatusCode;

    fn unimplemented(&self) -> Self::Error {
        StatusCode::OpUnsupported
    }

    async fn init(&mut self, _: u32, _: HashMap<String, String>) -> Result<Version, Self::Error> {
        let mut version = Version::new();
        version.extensions.insert(POSIX_RENAME.into(), "1".into());
        Ok(version)
    }

    async fn realpath(&mut self, id: u32, _: SftpString) -> Result<Name, Self::Error> {
        Ok(Name {
            id,
            files: vec![File::dummy("/")],
        })
    }

    async fn opendir(&mut self, id: u32, _: SftpString) -> Result<Handle, Self::Error> {
        self.listed = false;
        Ok(Handle {
            id,
            handle: "/".into(),
        })
    }

    async fn readdir(&mut self, id: u32, _: SftpHandle) -> Result<Name, Self::Error> {
        if std::mem::replace(&mut self.listed, true) {
            return Err(StatusCode::Eof);
        }
        let files = self
            .data
            .keys()
            .map(|path| File::new(&path[1..], self.attrs(path).unwrap()))
            .collect();
        Ok(Name { id, files })
    }

    async fn open(
        &mut self,
        id: u32,
        filename: SftpString,
        flags: OpenFlags,
        attrs: FileAttributes,
    ) -> Result<Handle, Self::Error> {
        if flags.contains(OpenFlags::CREATE) {
            if self.data.contains_key(filename.as_bytes()) && flags.contains(OpenFlags::EXCLUDE) {
                return Err(StatusCode::Failure);
            }
            self.data
                .entry(filename.as_bytes().to_vec())
                .or_insert_with(|| (Vec::new(), attrs.permissions.unwrap_or(0o644)));
        } else {
            self.attrs(filename.as_bytes())?;
        }
        Ok(Handle {
            id,
            handle: filename.into_bytes().into(),
        })
    }

    async fn close(&mut self, id: u32, _: SftpHandle) -> Result<Status, Self::Error> {
        Ok(ok(id))
    }

    async fn read(
        &mut self,
        id: u32,
        handle: SftpHandle,
        offset: u64,
        len: u32,
    ) -> Result<Data, Self::Error> {
        let (data, _) = self
            .data
            .get(handle.as_bytes())
            .ok_or(StatusCode::NoSuchFile)?;
        let start = offset as usize;
        if start >= data.len() {
            return Err(StatusCode::Eof);
        }
        Ok(Data {
            id,
            data: data[start..data.len().min(start + len as usize)].to_vec(),
        })
    }

    async fn write(
        &mut self,
        id: u32,
        handle: SftpHandle,
        offset: u64,
        data: Vec<u8>,
    ) -> Result<Status, Self::Error> {
        let (contents, _) = self
            .data
            .get_mut(handle.as_bytes())
            .ok_or(StatusCode::NoSuchFile)?;
        let start = offset as usize;
        let end = start + data.len();
        contents.resize(contents.len().max(end), 0);
        contents[start..end].copy_from_slice(&data);
        Ok(ok(id))
    }

    async fn lstat(&mut self, id: u32, path: SftpString) -> Result<Attrs, Self::Error> {
        Ok(Attrs {
            id,
            attrs: self.attrs(path.as_bytes())?,
        })
    }

    async fn stat(&mut self, id: u32, path: SftpString) -> Result<Attrs, Self::Error> {
        self.lstat(id, path).await
    }

    async fn fstat(&mut self, id: u32, handle: SftpHandle) -> Result<Attrs, Self::Error> {
        Ok(Attrs {
            id,
            attrs: self.attrs(handle.as_bytes())?,
        })
    }

    async fn setstat(
        &mut self,
        id: u32,
        path: SftpString,
        attrs: FileAttributes,
    ) -> Result<Status, Self::Error> {
        let (_, mode) = self
            .data
            .get_mut(path.as_bytes())
            .ok_or(StatusCode::NoSuchFile)?;
        *mode = attrs.permissions.unwrap();
        Ok(ok(id))
    }

    async fn rename(
        &mut self,
        id: u32,
        old: SftpString,
        new: SftpString,
    ) -> Result<Status, Self::Error> {
        if self.data.contains_key(new.as_bytes()) {
            return Err(StatusCode::Failure);
        }
        self.replace(old, new)?;
        Ok(ok(id))
    }

    async fn remove(&mut self, id: u32, path: SftpString) -> Result<Status, Self::Error> {
        self.data
            .remove(path.as_bytes())
            .ok_or(StatusCode::NoSuchFile)?;
        Ok(ok(id))
    }

    async fn extended(
        &mut self,
        id: u32,
        request: String,
        data: Vec<u8>,
    ) -> Result<Packet, Self::Error> {
        assert_eq!(request, POSIX_RENAME);
        let (old, new) = russh_sftp::de::from_bytes(&mut data.into()).unwrap();
        self.replace(old, new)?;
        Ok(ok(id).into())
    }
}

#[tokio::test]
async fn sftp_browses_transfers_and_edits_files() {
    let path = SftpString::from(&b"/raw-\xff.txt"[..]);
    let mut files = Files::default();
    files
        .data
        .insert(path.as_bytes().to_vec(), (b"old\r\n".to_vec(), 0o640));
    let (client, server) = tokio::io::duplex(64 * 1024);
    server::run(server, files).await;
    let sftp = SftpSession::new(client).await.unwrap();
    sftp.set_timeout(2);
    let (_connected, stop) = watch::channel(false);
    let listing = directory(&sftp, ".".into()).await.unwrap();
    assert_eq!(listing.entries[0].path, path.as_bytes());

    let old = open_text(&sftp, path.clone()).await.unwrap();
    let edited = save_text(
        &sftp,
        path.clone(),
        &old.revision,
        "new\n".into(),
        stop.clone(),
    )
    .await
    .unwrap();
    assert_eq!(edited.text, "new\r\n");
    assert_eq!(
        sftp.metadata(path.clone())
            .await
            .unwrap()
            .permissions
            .unwrap()
            & 0o777,
        0o640
    );
    let stale = save_text(
        &sftp,
        path.clone(),
        &old.revision,
        "stale".into(),
        stop.clone(),
    )
    .await;
    assert!(matches!(stale, Err(error) if error.contains("changed")));
    assert_eq!(
        open_text(&sftp, path.clone()).await.unwrap().text,
        "new\r\n"
    );

    let local = tempfile::tempdir().unwrap();
    let destination = local.path().join("download.txt");
    download(&sftp, path, &destination, stop.clone())
        .await
        .unwrap();
    assert_eq!(tokio::fs::read(&destination).await.unwrap(), b"new\r\n");
    let source = local.path().join("upload.bin");
    let binary = vec![0xff; 80 * 1024];
    tokio::fs::write(&source, &binary).await.unwrap();
    upload(&sftp, "/".into(), &source, stop.clone(), |_, _, _, _| {})
        .await
        .unwrap();
    tokio::fs::write(&source, b"must not overwrite")
        .await
        .unwrap();
    assert!(
        upload(&sftp, "/".into(), &source, stop.clone(), |_, _, _, _| {})
            .await
            .is_err()
    );
    download(&sftp, "/upload.bin".into(), &destination, stop)
        .await
        .unwrap();
    assert_eq!(tokio::fs::read(&destination).await.unwrap(), binary);

    change(
        &sftp,
        Change::Rename {
            path: b"/upload.bin".to_vec(),
            name: "renamed.bin".into(),
        },
    )
    .await
    .unwrap();
    change(
        &sftp,
        Change::Delete {
            path: b"/renamed.bin".to_vec(),
        },
    )
    .await
    .unwrap();
    let listing = directory(&sftp, "/".into()).await.unwrap();
    assert_eq!(listing.entries.len(), 1);
}
