//! vendor shim `sftp` (owner: G4) -- stand-in for github.com/pkg/sftp.
//! Only the server-side request API used by cmd/sftp-server*.go is modelled.
//! The SFTP wire protocol itself is not implemented (TODO(port)): a real implementation needs an
//! SFTP packet codec over the ssh channel (e.g. russh-sftp).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use crate::vendor::context::Context;
use once_cell::sync::Lazy;
use std::sync::Arc;

// SFTP status codes (SSH_FX_*).
pub const sshFxOk: u32 = 0;
pub const sshFxEOF: u32 = 1;
pub const sshFxNoSuchFile: u32 = 2;
pub const sshFxPermissionDenied: u32 = 3;
pub const sshFxFailure: u32 = 4;
pub const sshFxBadMessage: u32 = 5;
pub const sshFxNoConnection: u32 = 6;
pub const sshFxConnectionLost: u32 = 7;
pub const sshFxOpUnsupported: u32 = 8;

/// StatusError is returned by an SFTP server to report an error to the client.
#[derive(Debug, Clone, PartialEq)]
pub struct StatusError {
    pub Code: u32,
    pub msg: String,
    pub lang: String,
}

impl StatusError {
    pub fn fxName(&self) -> &'static str {
        match self.Code {
            0 => "SSH_FX_OK",
            1 => "SSH_FX_EOF",
            2 => "SSH_FX_NO_SUCH_FILE",
            3 => "SSH_FX_PERMISSION_DENIED",
            4 => "SSH_FX_FAILURE",
            5 => "SSH_FX_BAD_MESSAGE",
            6 => "SSH_FX_NO_CONNECTION",
            7 => "SSH_FX_CONNECTION_LOST",
            8 => "SSH_FX_OP_UNSUPPORTED",
            _ => "SSH_FX_UNKNOWN",
        }
    }
}

impl std::fmt::Display for StatusError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "sftp: {:?} ({})", self.msg, self.fxName())
    }
}

impl std::error::Error for StatusError {}

fn fxerr(code: u32) -> StatusError {
    let msg = match code {
        0 => "success",
        1 => "end of file",
        2 => "no such file",
        3 => "permission denied",
        4 => "failure",
        5 => "bad message",
        6 => "no connection",
        7 => "connection lost",
        8 => "operation unsupported",
        _ => "unknown",
    };
    StatusError { Code: code, msg: msg.to_string(), lang: String::new() }
}

// Errors returned by handlers.
pub static ErrSSHFxEOF: Lazy<StatusError> = Lazy::new(|| fxerr(sshFxEOF));
pub static ErrSSHFxNoSuchFile: Lazy<StatusError> = Lazy::new(|| fxerr(sshFxNoSuchFile));
pub static ErrSSHFxPermissionDenied: Lazy<StatusError> = Lazy::new(|| fxerr(sshFxPermissionDenied));
pub static ErrSSHFxFailure: Lazy<StatusError> = Lazy::new(|| fxerr(sshFxFailure));
pub static ErrSSHFxBadMessage: Lazy<StatusError> = Lazy::new(|| fxerr(sshFxBadMessage));
pub static ErrSSHFxNoConnection: Lazy<StatusError> = Lazy::new(|| fxerr(sshFxNoConnection));
pub static ErrSSHFxConnectionLost: Lazy<StatusError> = Lazy::new(|| fxerr(sshFxConnectionLost));
pub static ErrSSHFxOpUnsupported: Lazy<StatusError> = Lazy::new(|| fxerr(sshFxOpUnsupported));

/// FileOpenFlags defines Open flags used for ssh file-open requests (sftp.FileOpenFlags).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FileOpenFlags {
    pub Read: bool,
    pub Write: bool,
    pub Append: bool,
    pub Creat: bool,
    pub Trunc: bool,
    pub Excl: bool,
}

/// FileAttrFlags (sftp.FileAttrFlags).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FileAttrFlags {
    pub Size: bool,
    pub UidGid: bool,
    pub Permissions: bool,
    pub Acmodtime: bool,
}

/// FileStat holds the attributes sent with SETSTAT/OPEN requests (sftp.FileStat).
#[derive(Debug, Clone, Default)]
pub struct FileStat {
    pub Size: u64,
    pub Mode: u32,
    pub Mtime: u32,
    pub Atime: u32,
    pub UID: u32,
    pub GID: u32,
    pub Extended: Vec<(String, String)>,
}

/// Request contains the data and state for the incoming service request (sftp.Request).
#[derive(Clone, Default)]
pub struct Request {
    /// Get, Put, Setstat, Stat, Rename, Remove, Rmdir, Mkdir, List, Readlink, Link, Symlink
    pub Method: String,
    pub Filepath: String,
    pub Flags: u32,
    pub Attrs: Vec<u8>, // convert to FileAttrFlags/FileStat via AttrFlags()/Attributes()
    pub Target: String, // for renames and sym-links
    pub ctx: Option<Context>,
}

impl Request {
    pub fn new(method: &str, path: &str) -> Request {
        Request { Method: method.to_string(), Filepath: path.to_string(), ..Default::default() }
    }

    /// Context returns the request's context.
    pub fn Context(&self) -> Context {
        match &self.ctx {
            Some(c) => c.clone(),
            None => crate::vendor::context::Background(),
        }
    }

    /// WithContext returns a copy of the request with the given context.
    pub fn WithContext(&self, ctx: Context) -> Request {
        let mut r = self.clone();
        r.ctx = Some(ctx);
        r
    }

    /// Pflags returns the flags as a FileOpenFlags.
    pub fn Pflags(&self) -> FileOpenFlags {
        // SSH_FXF_* bit values.
        const READ: u32 = 0x1;
        const WRITE: u32 = 0x2;
        const APPEND: u32 = 0x4;
        const CREAT: u32 = 0x8;
        const TRUNC: u32 = 0x10;
        const EXCL: u32 = 0x20;
        FileOpenFlags {
            Read: self.Flags & READ != 0,
            Write: self.Flags & WRITE != 0,
            Append: self.Flags & APPEND != 0,
            Creat: self.Flags & CREAT != 0,
            Trunc: self.Flags & TRUNC != 0,
            Excl: self.Flags & EXCL != 0,
        }
    }

    /// AttrFlags returns a FileAttrFlags (TODO(port): decode from the wire-format Attrs).
    pub fn AttrFlags(&self) -> FileAttrFlags {
        FileAttrFlags::default()
    }

    /// Attributes returns the file attributes (TODO(port): decode from the wire-format Attrs).
    pub fn Attributes(&self) -> FileStat {
        FileStat::default()
    }
}

/// ReaderAt is io.ReaderAt (returned by the FileGet handler).
#[async_trait::async_trait]
pub trait ReaderAt: Send + Sync {
    async fn ReadAt(&self, buf: &mut [u8], offset: i64) -> Result<usize>;
}

/// WriterAt is io.WriterAt (returned by the FilePut handler).
pub trait WriterAt: Send + Sync {
    fn WriteAt(&self, b: &[u8], offset: i64) -> Result<usize>;
}

/// ListerAt does for file lists what io.ReaderAt does for files.
pub trait ListerAt: Send + Sync {
    /// ListAt should return the number of entries copied and an io.EOF error if at end of list.
    fn ListAt(&self, ls: &mut [Arc<crate::vendor::os::FileInfo>], offset: i64) -> (usize, Option<Error>);
}

/// Handlers contains the 4 SFTP server request handlers (FileReader, FileWriter, FileCmder, FileLister).
/// The driver (cmd.sftpDriver) implements all four; they are kept type-erased here.
#[derive(Clone)]
pub struct Handlers {
    pub FileGet: Arc<dyn std::any::Any + Send + Sync>,
    pub FilePut: Arc<dyn std::any::Any + Send + Sync>,
    pub FileCmd: Arc<dyn std::any::Any + Send + Sync>,
    pub FileList: Arc<dyn std::any::Any + Send + Sync>,
}

/// RequestServerOption is a function that configures a RequestServer.
#[derive(Clone, Default)]
pub struct RequestServerOption {
    pub allocator: bool,
    pub maxTxPacket: u32,
}

/// WithRSAllocator enables the allocator usage (sftp.WithRSAllocator).
pub fn WithRSAllocator() -> RequestServerOption {
    RequestServerOption { allocator: true, maxTxPacket: 0 }
}

/// WithRSMaxTxPacket sets the maximum size of the payload returned to the client.
pub fn WithRSMaxTxPacket(sz: u32) -> RequestServerOption {
    RequestServerOption { allocator: false, maxTxPacket: sz }
}

/// RequestServer abstracts the sftp protocol with an http request-like protocol.
pub struct RequestServer {
    pub handlers: Handlers,
    pub opts: RequestServerOption,
}

/// NewRequestServer creates/allocates/returns a new RequestServer over the given channel
/// (anything that implements io.ReadWriteCloser; here the ssh channel).
pub fn NewRequestServer<C>(rwc: C, h: Handlers, opts: RequestServerOption) -> RequestServer {
    // TODO(port): keep rwc and run the SFTP packet loop in Serve
    RequestServer { handlers: h, opts }
}

impl RequestServer {
    /// Serve requests for user session.
    pub fn Serve(&self) -> Result<()> {
        // The SFTP packet codec (pkg/sftp request-server) is not implemented, and no SSH transport delivers channels to it
        // (see pkg::sftp::Server): report that instead of panicking.
        Err(anyhow!("sftp.RequestServer.Serve: the SFTP protocol loop is not implemented in this build"))
    }

    /// Close the read/write/closer to trigger exiting the main server loop.
    pub fn Close(&self) -> Result<()> {
        // TODO(port): close the underlying channel
        Ok(())
    }
}
