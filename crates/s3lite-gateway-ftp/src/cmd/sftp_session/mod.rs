//! The SFTP server session: `russh-sftp` speaks the protocol (packets, versions, handles on the wire), the
//! [`SftpSession`] handler maps its requests to an [`SftpBackend`] (the S3 gateway driver, or an in-memory double in
//! the tests) and keeps what the SFTP request/handle model needs: the open handles with their reader, writer or
//! directory listing.
//!
//! Requests are served one at a time in the order the client sent them. A failed request answers a status packet with
//! the SSH_FX code of the error: a missing file is `NO_SUCH_FILE`, [`SftpError::unsupported`] is `OP_UNSUPPORTED`,
//! everything else is `FAILURE` with the error text as the message.
use crate::prelude::*;
use async_trait::async_trait;
use russh_sftp::protocol::StatusCode;
use russh_sftp::server::StatusReply;

mod entry;
mod handler;

pub use entry::{attributes, bare_name, long_name, mode_string, name_entry, posix_mode, FileInfo};
pub use handler::{serve, SftpSession};

/// An error with the SSH_FX status code it is answered with.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("sftp: {msg:?} ({code:?})")]
pub struct SftpError {
    pub code: StatusCode,
    pub msg: String,
}

impl SftpError {
    pub fn new(code: StatusCode, msg: &str) -> SftpError {
        SftpError { code, msg: msg.to_string() }
    }

    /// `SSH_FX_OP_UNSUPPORTED`, the answer to setstat, rename, links and the OpenSSH extensions.
    pub fn unsupported() -> SftpError {
        SftpError::new(StatusCode::OpUnsupported, "operation unsupported")
    }

    /// The status of a backend error: a typed [`SftpError`] keeps its code, a missing file is `NO_SUCH_FILE`, anything else
    /// is `FAILURE`; the message is the error text.
    pub fn from_error(err: &Error) -> SftpError {
        if let Some(se) = s3lite_errkit::find::<_, SftpError>(err) {
            return se.clone();
        }
        let code = if s3lite_errkit::has_io_kind(err, std::io::ErrorKind::NotFound) { StatusCode::NoSuchFile } else { StatusCode::Failure };
        SftpError { code, msg: err.to_string() }
    }
}

impl From<SftpError> for StatusReply {
    fn from(e: SftpError) -> StatusReply {
        StatusReply::new(e.code).with_message(e.msg).with_language_tag("")
    }
}

/// Reads an open file at any offset (many reads in flight, so the offset is part of the call).
#[async_trait]
pub trait ReaderAt: Send + Sync {
    /// Fills `buf` from `offset`; fewer bytes than asked for means the end of the file, zero for a non-empty buffer is EOF.
    async fn read_at(&self, buf: &mut [u8], offset: u64) -> Result<usize>;
    async fn close(&self) -> Result<()> {
        Ok(())
    }
}

/// Writes an upload at any offset. The calls may block (pipes into the upload), the session runs them on the blocking
/// pool.
pub trait WriterAt: Send + Sync {
    fn write_at(&self, b: &[u8], offset: u64) -> Result<usize>;
    /// Ends the upload (a missing segment or a failed upload is an error here).
    fn close(&self) -> Result<()> {
        Ok(())
    }
    /// The transfer was aborted (the client vanished, the connection dropped) before `close`; `close` follows.
    fn transfer_error(&self, _err: &Error) {}
}

/// The path based commands of SFTP.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CmdKind {
    Setstat,
    Rename,
    Rmdir,
    Mkdir,
    Link,
    Symlink,
    Remove,
}

impl CmdKind {
    /// The name the request is traced under.
    pub fn method(self) -> &'static str {
        match self {
            CmdKind::Setstat => "Setstat",
            CmdKind::Rename => "Rename",
            CmdKind::Rmdir => "Rmdir",
            CmdKind::Mkdir => "Mkdir",
            CmdKind::Link => "Link",
            CmdKind::Symlink => "Symlink",
            CmdKind::Remove => "Remove",
        }
    }
}

/// One path based command (`target` is the second path of renames and links).
#[derive(Clone, Debug)]
pub struct FileCmd {
    pub kind: CmdKind,
    pub path: String,
    pub target: String,
}

/// What the session serves its requests from. Paths are absolute and cleaned.
#[async_trait]
pub trait SftpBackend: Send + Sync {
    /// Opens an object for reading.
    async fn file_read(&self, path: &str) -> Result<Arc<dyn ReaderAt>>;
    /// Starts an upload.
    async fn file_write(&self, path: &str) -> Result<Arc<dyn WriterAt>>;
    /// Make / remove directories and files; the commands the backend does not do fail with [`SftpError::unsupported`].
    async fn file_cmd(&self, cmd: &FileCmd) -> Result<()>;
    /// The entries of a directory.
    async fn file_list(&self, path: &str) -> Result<Vec<Arc<FileInfo>>>;
    /// The entry of one path.
    async fn file_stat(&self, path: &str) -> Result<Arc<FileInfo>>;
}
