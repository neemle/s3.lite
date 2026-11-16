//! The `russh-sftp` request handler over an [`SftpBackend`].
use super::entry::{bare_name, name_entry};
use super::{CmdKind, FileCmd, FileInfo, ReaderAt, SftpBackend, SftpError, WriterAt};
use crate::prelude::*;
use russh_sftp::protocol::{Attrs, Data, FileAttributes, Handle, Name, OpenFlags, Packet, Status, StatusCode, Version};
use russh_sftp::server::Handler;
use std::collections::HashMap;

/// The number of directory entries one SSH_FXP_READDIR returns.
const MAX_FILELIST: usize = 100;
/// The most data one SSH_FXP_READ returns.
const MAX_TX_PACKET: u32 = 1 << 15;
/// The OpenSSH extensions announced in SSH_FXP_VERSION; all of them are answered with "operation unsupported".
const EXTENSIONS: [(&str, &str); 3] = [("hardlink@openssh.com", "1"), ("posix-rename@openssh.com", "1"), ("statvfs@openssh.com", "2")];

enum Kind {
    Read(Arc<dyn ReaderAt>),
    Write(Arc<dyn WriterAt>),
    Dir { entries: Vec<Arc<FileInfo>>, offset: usize },
}

// an open handle: the path it was opened for and what it reads, writes or lists
struct Open {
    path: String,
    kind: Kind,
}

/// One SFTP session: the open handles and the backend the requests go to.
pub struct SftpSession {
    backend: Arc<dyn SftpBackend>,
    open: HashMap<String, Open>,
    next_handle: u64,
}

/// Serves an SFTP session on the stream of a "sftp" subsystem channel until the client goes away.
pub async fn serve<S>(stream: S, backend: Arc<dyn SftpBackend>)
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    russh_sftp::server::run(stream, SftpSession::new(backend)).await
}

// path.Clean of a slash separated path
fn clean_slashes(p: &str) -> String {
    let rooted = p.starts_with('/');
    let mut out: Vec<&str> = Vec::new();
    for seg in p.split('/') {
        match seg {
            "" | "." => {}
            ".." if out.last().is_some_and(|l| *l != "..") => {
                out.pop();
            }
            ".." if rooted => {}
            s => out.push(s),
        }
    }
    let body = out.join("/");
    match (rooted, body.is_empty()) {
        (true, _) => format!("/{}", body),
        (false, true) => ".".to_string(),
        (false, false) => body,
    }
}

// a client path as an absolute cleaned path (relative paths are relative to the root)
fn abs_path(p: &str) -> String {
    let c = clean_slashes(p);
    if c.starts_with('/') {
        c
    } else {
        clean_slashes(&format!("/{}", c))
    }
}

fn ok_status(id: u32) -> Status {
    Status { id, status_code: StatusCode::Ok, error_message: String::new(), language_tag: String::new() }
}

fn bad_handle() -> SftpError {
    SftpError::new(StatusCode::Failure, "bad file descriptor")
}

fn to_status(err: Error) -> SftpError {
    SftpError::from_error(&err)
}

impl SftpSession {
    pub fn new(backend: Arc<dyn SftpBackend>) -> SftpSession {
        SftpSession { backend, open: HashMap::new(), next_handle: 0 }
    }

    fn register(&mut self, open: Open) -> String {
        self.next_handle += 1;
        let handle = self.next_handle.to_string();
        self.open.insert(handle.clone(), open);
        handle
    }

    async fn command(&self, id: u32, kind: CmdKind, path: &str, target: &str) -> Result<Status, SftpError> {
        let cmd = FileCmd { kind, path: abs_path(path), target: abs_path(target) };
        self.backend.file_cmd(&cmd).await.map_err(to_status)?;
        Ok(ok_status(id))
    }

    async fn stat_attrs(&self, id: u32, path: &str) -> Result<Attrs, SftpError> {
        let info = self.backend.file_stat(&abs_path(path)).await.map_err(to_status)?;
        Ok(Attrs { id, attrs: super::attributes(&info) })
    }
}

// the end of the handles of a session that ends without closing them: every open upload is told about the failed
// transfer and closed (on the blocking pool, closing waits for the upload)
impl Drop for SftpSession {
    fn drop(&mut self) {
        let writers: Vec<Arc<dyn WriterAt>> = self
            .open
            .drain()
            .filter_map(|(_, o)| match o.kind {
                Kind::Write(writer) => Some(writer),
                _ => None,
            })
            .collect();
        if writers.is_empty() {
            return;
        }
        let abort = move || {
            for w in writers {
                w.transfer_error(&anyhow!("unexpected EOF"));
                let _ = w.close();
            }
        };
        match tokio::runtime::Handle::try_current() {
            Ok(h) => {
                h.spawn_blocking(abort);
            }
            Err(_) => abort(),
        }
    }
}

impl Handler for SftpSession {
    type Error = SftpError;

    fn unimplemented(&self) -> SftpError {
        SftpError::unsupported()
    }

    async fn init(&mut self, _version: u32, _extensions: HashMap<String, String>) -> Result<Version, SftpError> {
        let mut v = Version::new();
        v.extensions = EXTENSIONS.iter().map(|(k, d)| (k.to_string(), d.to_string())).collect();
        Ok(v)
    }

    async fn open(&mut self, id: u32, filename: String, pflags: OpenFlags, _attrs: FileAttributes) -> Result<Handle, SftpError> {
        let path = abs_path(&filename);
        let writing = pflags.intersects(OpenFlags::WRITE | OpenFlags::APPEND | OpenFlags::CREATE | OpenFlags::TRUNCATE);
        let kind = if writing {
            Kind::Write(self.backend.file_write(&path).await.map_err(to_status)?)
        } else if pflags.contains(OpenFlags::READ) {
            Kind::Read(self.backend.file_read(&path).await.map_err(to_status)?)
        } else {
            return Err(SftpError::new(StatusCode::Failure, "bad file flags"));
        };
        Ok(Handle { id, handle: self.register(Open { path, kind }) })
    }

    async fn opendir(&mut self, id: u32, path: String) -> Result<Handle, SftpError> {
        let path = abs_path(&path);
        let entries = self.backend.file_list(&path).await.map_err(to_status)?;
        Ok(Handle { id, handle: self.register(Open { path, kind: Kind::Dir { entries, offset: 0 } }) })
    }

    async fn close(&mut self, id: u32, handle: String) -> Result<Status, SftpError> {
        let Some(open) = self.open.remove(&handle) else {
            return Err(bad_handle());
        };
        match open.kind {
            Kind::Write(writer) => {
                tokio::task::spawn_blocking(move || writer.close())
                    .await
                    .map_err(|e| SftpError::new(StatusCode::Failure, &e.to_string()))?
                    .map_err(to_status)?;
            }
            Kind::Read(reader) => reader.close().await.map_err(to_status)?,
            Kind::Dir { .. } => {}
        }
        Ok(ok_status(id))
    }

    async fn read(&mut self, id: u32, handle: String, offset: u64, len: u32) -> Result<Data, SftpError> {
        let reader = match self.open.get(&handle).ok_or_else(bad_handle)?.kind {
            Kind::Read(ref r) => r.clone(),
            _ => return Err(SftpError::new(StatusCode::Failure, "unexpected read packet")),
        };
        let want = len.min(MAX_TX_PACKET) as usize;
        let mut buf = vec![0u8; want];
        match reader.read_at(&mut buf, offset).await.map_err(to_status)? {
            0 if want > 0 => Err(SftpError::new(StatusCode::Eof, "EOF")),
            n => {
                buf.truncate(n);
                Ok(Data { id, data: buf })
            }
        }
    }

    async fn write(&mut self, id: u32, handle: String, offset: u64, data: Vec<u8>) -> Result<Status, SftpError> {
        let writer = match self.open.get(&handle).ok_or_else(bad_handle)?.kind {
            Kind::Write(ref w) => w.clone(),
            _ => return Err(SftpError::new(StatusCode::Failure, "unexpected write packet")),
        };
        let wrote = tokio::task::spawn_blocking(move || writer.write_at(&data, offset)).await;
        wrote.map_err(|e| SftpError::new(StatusCode::Failure, &e.to_string()))?.map_err(to_status)?;
        Ok(ok_status(id))
    }

    async fn readdir(&mut self, id: u32, handle: String) -> Result<Name, SftpError> {
        let open = self.open.get_mut(&handle).ok_or_else(bad_handle)?;
        let Kind::Dir { entries, offset } = &mut open.kind else {
            return Err(SftpError::new(StatusCode::Failure, "unexpected dir packet"));
        };
        let end = (*offset + MAX_FILELIST).min(entries.len());
        let files: Vec<_> = entries[*offset..end].iter().map(|fi| name_entry(fi)).collect();
        if files.is_empty() {
            return Err(SftpError::new(StatusCode::Eof, "EOF"));
        }
        *offset = end;
        Ok(Name { id, files })
    }

    async fn stat(&mut self, id: u32, path: String) -> Result<Attrs, SftpError> {
        self.stat_attrs(id, &path).await
    }

    async fn lstat(&mut self, id: u32, path: String) -> Result<Attrs, SftpError> {
        self.stat_attrs(id, &path).await
    }

    async fn fstat(&mut self, id: u32, handle: String) -> Result<Attrs, SftpError> {
        let path = self.open.get(&handle).ok_or_else(bad_handle)?.path.clone();
        self.stat_attrs(id, &path).await
    }

    async fn setstat(&mut self, id: u32, path: String, _attrs: FileAttributes) -> Result<Status, SftpError> {
        self.command(id, CmdKind::Setstat, &path, "").await
    }

    async fn fsetstat(&mut self, id: u32, handle: String, _attrs: FileAttributes) -> Result<Status, SftpError> {
        let path = self.open.get(&handle).ok_or_else(bad_handle)?.path.clone();
        self.command(id, CmdKind::Setstat, &path, "").await
    }

    async fn remove(&mut self, id: u32, filename: String) -> Result<Status, SftpError> {
        self.command(id, CmdKind::Remove, &filename, "").await
    }

    async fn mkdir(&mut self, id: u32, path: String, _attrs: FileAttributes) -> Result<Status, SftpError> {
        self.command(id, CmdKind::Mkdir, &path, "").await
    }

    async fn rmdir(&mut self, id: u32, path: String) -> Result<Status, SftpError> {
        self.command(id, CmdKind::Rmdir, &path, "").await
    }

    async fn realpath(&mut self, id: u32, path: String) -> Result<Name, SftpError> {
        Ok(Name { id, files: vec![bare_name(abs_path(&path))] })
    }

    async fn rename(&mut self, id: u32, oldpath: String, newpath: String) -> Result<Status, SftpError> {
        self.command(id, CmdKind::Rename, &oldpath, &newpath).await
    }

    async fn readlink(&mut self, id: u32, path: String) -> Result<Name, SftpError> {
        let info = self.backend.file_stat(&abs_path(&path)).await.map_err(to_status)?;
        Ok(Name { id, files: vec![bare_name(info.name.clone())] })
    }

    async fn symlink(&mut self, id: u32, linkpath: String, targetpath: String) -> Result<Status, SftpError> {
        self.command(id, CmdKind::Symlink, &targetpath, &linkpath).await
    }

    async fn extended(&mut self, id: u32, request: String, data: Vec<u8>) -> Result<Packet, SftpError> {
        let (kind, from) = match request.as_str() {
            "posix-rename@openssh.com" => (CmdKind::Rename, ext_paths(&data)),
            "hardlink@openssh.com" => (CmdKind::Link, ext_paths(&data)),
            _ => return Err(SftpError::unsupported()),
        };
        let (old, new) = from.ok_or_else(|| SftpError::new(StatusCode::BadMessage, "bad message"))?;
        self.command(id, kind, &old, &new).await.map(Packet::Status)
    }
}

// the two string fields of the posix-rename and hardlink extensions
fn ext_paths(data: &[u8]) -> Option<(String, String)> {
    fn take(d: &[u8]) -> Option<(String, &[u8])> {
        let len = u32::from_be_bytes(d.get(..4)?.try_into().ok()?) as usize;
        let s = String::from_utf8_lossy(d.get(4..4 + len)?).into_owned();
        Some((s, &d[4 + len..]))
    }
    let (a, rest) = take(data)?;
    let (b, _) = take(rest)?;
    Some((a, b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_cleaned_and_rooted() {
        assert_eq!(abs_path("a/b/../c"), "/a/c");
        assert_eq!(abs_path("/../x"), "/x");
        assert_eq!(abs_path(""), "/");
        assert_eq!(abs_path("/b//a.txt/"), "/b/a.txt");
    }

    #[test]
    fn extension_paths_parse() {
        let mut d = Vec::new();
        for s in ["/a", "/b"] {
            d.extend_from_slice(&(s.len() as u32).to_be_bytes());
            d.extend_from_slice(s.as_bytes());
        }
        assert_eq!(ext_paths(&d), Some(("/a".to_string(), "/b".to_string())));
        assert_eq!(ext_paths(&d[..6]), None);
    }
}
