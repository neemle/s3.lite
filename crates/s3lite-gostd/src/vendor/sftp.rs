//! vendor shim `sftp` (owner: G4) -- stand-in for github.com/pkg/sftp.
//! Only the server-side request API used by cmd/sftp-server*.go is modelled: `RequestServer` speaks SFTP protocol
//! version 3 over an ssh channel (`wire` is the packet codec, `ls` the attribute / long name encoding, `serve` the
//! request loop) and routes the requests to the four handler traits exactly like pkg/sftp's request-server.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use s3lite_ctx::Ctx;
use once_cell::sync::Lazy;
use std::sync::Arc;

mod file_info;
pub mod ls;
mod serve;
pub use file_info::FileInfo;
pub mod wire;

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
        0 => "OK",
        1 => "EOF",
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
    pub ctx: Option<Ctx>,
}

impl Request {
    pub fn new(method: &str, path: &str) -> Request {
        Request { Method: method.to_string(), Filepath: path.to_string(), ..Default::default() }
    }

    /// Context returns the request's context.
    pub fn Context(&self) -> Ctx {
        match &self.ctx {
            Some(c) => c.clone(),
            None => Ctx::background(),
        }
    }

    /// WithContext returns a copy of the request with the given context.
    pub fn WithContext(&self, ctx: Ctx) -> Request {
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

    /// AttrFlags returns a FileAttrFlags (Request.Flags holds the attribute flags of Setstat requests).
    pub fn AttrFlags(&self) -> FileAttrFlags {
        FileAttrFlags {
            Size: self.Flags & ls::ATTR_SIZE != 0,
            UidGid: self.Flags & ls::ATTR_UIDGID != 0,
            Permissions: self.Flags & ls::ATTR_PERMISSIONS != 0,
            Acmodtime: self.Flags & ls::ATTR_ACMODTIME != 0,
        }
    }

    /// Attributes returns the file attributes decoded from the wire-format Attrs (zero values when absent or short).
    pub fn Attributes(&self) -> FileStat {
        decodeFileStat(self.Flags, &self.Attrs).unwrap_or_default()
    }
}

// getFileStat - the attribute fields selected by `flags` (size, uid/gid, permissions, times, extended pairs)
fn decodeFileStat(flags: u32, b: &[u8]) -> Result<FileStat> {
    let mut c = wire::Cur::new(b);
    let mut fs = FileStat::default();
    if flags & ls::ATTR_SIZE != 0 {
        fs.Size = c.u64()?;
    }
    if flags & ls::ATTR_UIDGID != 0 {
        fs.UID = c.u32()?;
        fs.GID = c.u32()?;
    }
    if flags & ls::ATTR_PERMISSIONS != 0 {
        fs.Mode = c.u32()?;
    }
    if flags & ls::ATTR_ACMODTIME != 0 {
        fs.Atime = c.u32()?;
        fs.Mtime = c.u32()?;
    }
    if flags & ls::ATTR_EXTENDED != 0 {
        for _ in 0..c.u32()? {
            fs.Extended.push((c.string()?, c.string()?));
        }
    }
    Ok(fs)
}

/// ReaderAt is io.ReaderAt (returned by the FileGet handler): fewer bytes than asked for means the end of the file;
/// zero bytes for a non-empty buffer is io.EOF. `Close` is the optional io.Closer of the Go value.
#[async_trait::async_trait]
pub trait ReaderAt: Send + Sync {
    async fn ReadAt(&self, buf: &mut [u8], offset: i64) -> Result<usize>;
    async fn Close(&self) -> Result<()> {
        Ok(())
    }
}

/// WriterAt is io.WriterAt (returned by the FilePut handler), with the optional io.Closer and TransferError
/// interfaces of the Go value. All three may block, the request server calls them off the async workers.
pub trait WriterAt: Send + Sync {
    fn WriteAt(&self, b: &[u8], offset: i64) -> Result<usize>;
    fn Close(&self) -> Result<()> {
        Ok(())
    }
    /// TransferError is called when the transfer is aborted (client crash, dropped connection) before Close.
    fn TransferError(&self, err: &Error) {}
}

/// ListerAt does for file lists what io.ReaderAt does for files.
pub trait ListerAt: Send + Sync {
    /// ListAt should return the number of entries copied and an io.EOF error if at end of list.
    fn ListAt(&self, ls: &mut [Arc<FileInfo>], offset: i64) -> (usize, Option<Error>);
}

/// FileReader is the FileGet handler: it opens a file for reading.
#[async_trait::async_trait]
pub trait FileReader: Send + Sync {
    async fn Fileread(&self, r: &Request) -> Result<Arc<dyn ReaderAt>>;
}

/// FileWriter is the FilePut handler: it opens a file for writing.
#[async_trait::async_trait]
pub trait FileWriter: Send + Sync {
    async fn Filewrite(&self, r: &Request) -> Result<Arc<dyn WriterAt>>;
}

/// FileCmder is the FileCmd handler: Setstat, Rename, Rmdir, Mkdir, Link, Symlink and Remove.
#[async_trait::async_trait]
pub trait FileCmder: Send + Sync {
    async fn Filecmd(&self, r: &Request) -> Result<()>;
}

/// FileLister is the FileList handler: directory listings ("List") and file stats ("Stat").
#[async_trait::async_trait]
pub trait FileLister: Send + Sync {
    async fn Filelist(&self, r: &Request) -> Result<Box<dyn ListerAt>>;
}

/// Handlers contains the 4 SFTP server request handlers (FileReader, FileWriter, FileCmder, FileLister).
#[derive(Clone)]
pub struct Handlers {
    pub FileGet: Arc<dyn FileReader>,
    pub FilePut: Arc<dyn FileWriter>,
    pub FileCmd: Arc<dyn FileCmder>,
    pub FileList: Arc<dyn FileLister>,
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

/// The byte stream a RequestServer talks over (an ssh channel).
pub trait Stream: tokio::io::AsyncRead + tokio::io::AsyncWrite + Send + Unpin {}
impl<T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Send + Unpin> Stream for T {}

/// RequestServer abstracts the sftp protocol with an http request-like protocol.
pub struct RequestServer {
    pub handlers: Handlers,
    pub opts: RequestServerOption,
    pub(crate) io: parking_lot::Mutex<Option<Box<dyn Stream>>>,
    pub(crate) closed: tokio::sync::Notify,
}

/// NewRequestServer creates/allocates/returns a new RequestServer over the given channel
/// (anything that implements io.ReadWriteCloser; here the ssh channel).
pub fn NewRequestServer<C: Stream + 'static>(rwc: C, h: Handlers, opts: RequestServerOption) -> RequestServer {
    RequestServer {
        handlers: h,
        opts,
        io: parking_lot::Mutex::new(Some(Box::new(rwc))),
        closed: tokio::sync::Notify::new(),
    }
}

impl RequestServer {
    /// Close the read/write/closer to trigger exiting the main server loop.
    pub fn Close(&self) -> Result<()> {
        self.closed.notify_one();
        Ok(())
    }
}

/// io.EOF as the handlers report it: the end of a file or of a directory listing.
#[derive(Debug)]
pub struct EofError;

impl std::fmt::Display for EofError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "EOF")
    }
}

impl std::error::Error for EofError {}

/// EOF returns the io.EOF error.
pub fn EOF() -> Error {
    Error::new(EofError)
}

/// IsEOF - errors.Is(err, io.EOF)
pub fn IsEOF(err: &Error) -> bool {
    err.chain().any(|e| e.is::<EofError>())
}

/// statusFromError maps a handler error to an SSH_FXP_STATUS code and message (pkg/sftp server.go statusFromError).
pub fn statusFromError(err: &Error) -> (u32, String) {
    let msg = match s3lite_errkit::find::<_, StatusError>(&err) {
        Some(se) => se.msg.clone(),
        None => err.to_string(),
    };
    if s3lite_errkit::has_io_kind(err, std::io::ErrorKind::NotFound) {
        return (sshFxNoSuchFile, msg);
    }
    if IsEOF(err) {
        return (sshFxEOF, msg);
    }
    match s3lite_errkit::find::<_, StatusError>(&err) {
        Some(se) => (se.Code, msg),
        None => (sshFxFailure, msg),
    }
}
