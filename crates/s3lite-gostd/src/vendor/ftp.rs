//! vendor shim `ftp` (owner: G4) -- stand-in for goftp.io/server/v2.
//! The FTP server (RFC 959 subset with passive / active data connections, FEAT, SIZE, MDTM, REST, MLSD and
//! explicit / implicit FTPS via rustls) is implemented on top of the Driver trait.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use async_trait::async_trait;
use super::*;

/// Logger is the interface the FTP server uses to log (goftp `Logger`).
pub trait Logger: Send + Sync {
    fn Print(&self, sessionID: &str, message: &dyn std::fmt::Display);
    fn Printf(&self, sessionID: &str, format: &str, v: &[&dyn std::fmt::Display]);
    fn PrintCommand(&self, sessionID: &str, command: &str, params: &str);
    fn PrintResponse(&self, sessionID: &str, code: i32, message: &str);
}

/// DiscardLogger is a logger that prints nothing (goftp `DiscardLogger`).
#[derive(Debug, Clone, Default)]
pub struct DiscardLogger {}

impl Logger for DiscardLogger {
    fn Print(&self, sessionID: &str, message: &dyn std::fmt::Display) {}
    fn Printf(&self, sessionID: &str, format: &str, v: &[&dyn std::fmt::Display]) {}
    fn PrintCommand(&self, sessionID: &str, command: &str, params: &str) {}
    fn PrintResponse(&self, sessionID: &str, code: i32, message: &str) {}
}

/// Addr is a stand-in for Go `net.Addr`.
#[derive(Debug, Clone, Default)]
pub struct Addr(pub String);

impl Addr {
    pub fn Network(&self) -> String {
        "tcp".to_string()
    }
    pub fn String(&self) -> String {
        self.0.clone()
    }
}

impl std::fmt::Display for Addr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Session is an FTP control connection session (goftp `Session`).
#[derive(Debug, Clone, Default)]
pub struct Session {
    pub id: String,
    pub remoteAddr: Addr,
    pub loginUser: String,
    pub isLogin: bool,
}

impl Session {
    pub fn ID(&self) -> String {
        self.id.clone()
    }
    pub fn LoginUser(&self) -> String {
        self.loginUser.clone()
    }
    pub fn IsLogin(&self) -> bool {
        self.isLogin
    }
    pub fn RemoteAddr(&self) -> Addr {
        self.remoteAddr.clone()
    }
}

/// Context represents a context the driver may want to know.
#[derive(Debug, Clone, Default)]
pub struct Context {
    pub Sess: Arc<Session>,
    pub Cmd: String,
    pub Param: String,
    pub Data: HashMap<String, String>,
}

/// FileInfo mirrors Go `os.FileInfo` as used by the driver.
pub trait FileInfo: Send + Sync {
    fn Name(&self) -> String;
    fn Size(&self) -> i64;
    fn Mode(&self) -> super::os::FileMode;
    fn ModTime(&self) -> crate::domain::kernel::gotime::Time;
    fn IsDir(&self) -> bool;
    fn Sys(&self) -> Option<Box<dyn std::any::Any>>;
}

/// Driver is an interface that you will create to access the storage system.
#[async_trait]
pub trait Driver: Send + Sync {
    /// params  - a file path
    /// returns - a time indicating when the requested path was last modified
    ///         - an error if the file doesn't exist or the user lacks permissions
    async fn Stat(&self, ctx: &Context, path: &str) -> Result<Box<dyn FileInfo>>;

    /// params  - path, function on file or subdirectory within path
    /// returns - an error if the directory doesn't exist or the user lacks permissions
    async fn ListDir(&self, ctx: &Context, path: &str, callback: &mut (dyn FnMut(Box<dyn FileInfo>) -> Result<()> + Send)) -> Result<()>;

    /// params  - path
    /// returns - nil if the directory was deleted or any error encountered
    async fn DeleteDir(&self, ctx: &Context, path: &str) -> Result<()>;

    /// params  - path
    /// returns - nil if the file was deleted or any error encountered
    async fn DeleteFile(&self, ctx: &Context, path: &str) -> Result<()>;

    /// params  - from_path, to_path
    /// returns - nil if the file was renamed or any error encountered
    async fn Rename(&self, ctx: &Context, fromPath: &str, toPath: &str) -> Result<()>;

    /// params  - path
    /// returns - nil if the new directory was created or any error encountered
    async fn MakeDir(&self, ctx: &Context, path: &str) -> Result<()>;

    /// params  - path, filepos
    /// returns - a string with the file data, or an error
    async fn GetFile(&self, ctx: &Context, path: &str, offset: i64) -> Result<(i64, Box<dyn super::io::ReadCloser>)>;

    /// params  - destination path, an io.Reader containing the file data
    /// returns - the number of bytes written, or an error
    async fn PutFile(&self, ctx: &Context, destPath: &str, data: Box<dyn super::io::Reader>, offset: i64) -> Result<i64>;

    /// params  - username, password
    /// returns - true if the provided details are valid
    async fn CheckPasswd(&self, ctx: &Context, username: &str, password: &str) -> Result<bool>;
}

/// Perm represents the permissions of the server (goftp `Perm`).
pub trait Perm: Send + Sync {
    fn GetOwner(&self, path: &str) -> Result<String>;
    fn GetGroup(&self, path: &str) -> Result<String>;
    fn GetMode(&self, path: &str) -> Result<super::os::FileMode>;
    fn ChOwner(&self, path: &str, owner: &str) -> Result<()>;
    fn ChGroup(&self, path: &str, group: &str) -> Result<()>;
    fn ChMode(&self, path: &str, mode: super::os::FileMode) -> Result<()>;
}

/// SimplePerm tells the FTP server to use fixed owner/group for every file.
#[derive(Debug, Clone, Default)]
pub struct SimplePerm {
    pub owner: String,
    pub group: String,
}

/// NewSimplePerm creates a new SimplePerm.
pub fn NewSimplePerm(owner: &str, group: &str) -> Box<dyn Perm> {
    Box::new(SimplePerm { owner: owner.to_string(), group: group.to_string() })
}

impl Perm for SimplePerm {
    fn GetOwner(&self, path: &str) -> Result<String> {
        Ok(self.owner.clone())
    }
    fn GetGroup(&self, path: &str) -> Result<String> {
        Ok(self.group.clone())
    }
    fn GetMode(&self, path: &str) -> Result<super::os::FileMode> {
        // goftp: os.ModePerm (0777)
        Ok(os::FileMode(0o777))
    }
    fn ChOwner(&self, path: &str, owner: &str) -> Result<()> {
        Ok(())
    }
    fn ChGroup(&self, path: &str, group: &str) -> Result<()> {
        Ok(())
    }
    fn ChMode(&self, path: &str, mode: super::os::FileMode) -> Result<()> {
        Ok(())
    }
}

struct NullDriver;

#[async_trait]
impl Driver for NullDriver {
    async fn Stat(&self, ctx: &Context, path: &str) -> Result<Box<dyn FileInfo>> {
        Err(anyhow!("not implemented"))
    }
    async fn ListDir(&self, ctx: &Context, path: &str, callback: &mut (dyn FnMut(Box<dyn FileInfo>) -> Result<()> + Send)) -> Result<()> {
        Err(anyhow!("not implemented"))
    }
    async fn DeleteDir(&self, ctx: &Context, path: &str) -> Result<()> {
        Err(anyhow!("not implemented"))
    }
    async fn DeleteFile(&self, ctx: &Context, path: &str) -> Result<()> {
        Err(anyhow!("not implemented"))
    }
    async fn Rename(&self, ctx: &Context, fromPath: &str, toPath: &str) -> Result<()> {
        Err(anyhow!("not implemented"))
    }
    async fn MakeDir(&self, ctx: &Context, path: &str) -> Result<()> {
        Err(anyhow!("not implemented"))
    }
    async fn GetFile(&self, ctx: &Context, path: &str, offset: i64) -> Result<(i64, Box<dyn super::io::ReadCloser>)> {
        Err(anyhow!("not implemented"))
    }
    async fn PutFile(&self, ctx: &Context, destPath: &str, data: Box<dyn super::io::Reader>, offset: i64) -> Result<i64> {
        Err(anyhow!("not implemented"))
    }
    async fn CheckPasswd(&self, ctx: &Context, username: &str, password: &str) -> Result<bool> {
        Ok(false)
    }
}

/// Options contains parameters for server.NewServer().
pub struct Options {
    /// The driver that will be used to handle file system commands.
    pub Driver: Box<dyn Driver>,
    /// The Auth ... (kept for 1:1; unused by callers)
    pub Perm: Box<dyn Perm>,
    /// Server Name, Default is Go Ftp Server
    pub Name: String,
    /// The hostname that the FTP server should listen on. Optional, defaults to "::", which means all hostnames on ipv4 and ipv6.
    pub Hostname: String,
    /// Public IP of this server, for passive mode.
    pub PublicIP: String,
    /// Passive ports (e.g. "30000-40000")
    pub PassivePorts: String,
    /// The port that the FTP should listen on. Optional, defaults to 3000.
    pub Port: i32,
    /// use tls, default is false
    pub TLS: bool,
    /// if tls used, cert file is required
    pub CertFile: String,
    /// if tls used, key file is required
    pub KeyFile: String,
    /// If ture TLS is used in RFC4217 mode
    pub ExplicitFTPS: bool,
    /// If true, client must upgrade to TLS before login
    pub ForceTLS: bool,
    /// Welcome message
    pub WelcomeMessage: String,
    /// A logger implementation, if nil the StdLogger is used
    pub Logger: Box<dyn Logger>,
    /// Rate limit per connection bytes per second, 0 means no limit
    pub RateLimit: i64,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            Driver: Box::new(NullDriver),
            Perm: NewSimplePerm("nobody", "nobody"),
            Name: "Go FTP Server".to_string(),
            Hostname: String::new(),
            PublicIP: String::new(),
            PassivePorts: String::new(),
            Port: 3000,
            TLS: false,
            CertFile: String::new(),
            KeyFile: String::new(),
            ExplicitFTPS: false,
            ForceTLS: false,
            WelcomeMessage: String::new(),
            Logger: Box::new(DiscardLogger {}),
            RateLimit: 0,
        }
    }
}

/// Server is the FTP server.
pub struct Server {
    pub opts: Arc<Options>,
    quit: tokio_util::sync::CancellationToken,
    tls: Option<tokio_rustls::TlsAcceptor>,
    local: Arc<parking_lot::Mutex<Option<std::net::SocketAddr>>>,
}

/// NewServer initialises a new FTP server. Configuration options are provided via an instance of Options.
pub fn NewServer(opts: Options) -> Result<Server> {
    let tls = if opts.TLS { Some(ftpTLSAcceptor(&opts.CertFile, &opts.KeyFile)?) } else { None };
    Ok(Server { opts: Arc::new(opts), quit: tokio_util::sync::CancellationToken::new(), tls, local: Default::default() })
}

// ftpTLSAcceptor - the server TLS configuration from a PEM certificate chain and private key.
fn ftpTLSAcceptor(certFile: &str, keyFile: &str) -> Result<tokio_rustls::TlsAcceptor> {
    if certFile.is_empty() || keyFile.is_empty() {
        return Err(anyhow!("ftp: TLS requires a certificate and a key file"));
    }
    let certs = rustls_pemfile::certs(&mut std::io::BufReader::new(std::fs::File::open(certFile)?)).collect::<std::result::Result<Vec<_>, _>>()?;
    let key = rustls_pemfile::private_key(&mut std::io::BufReader::new(std::fs::File::open(keyFile)?))?.ok_or_else(|| anyhow!("ftp: no private key found in {}", keyFile))?;
    let cfg = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(certs, key)?;
    Ok(tokio_rustls::TlsAcceptor::from(Arc::new(cfg)))
}

impl Server {
    /// Addr returns the address the server is listening on (after ListenAndServe started).
    pub fn Addr(&self) -> Option<std::net::SocketAddr> {
        *self.local.lock()
    }

    /// ListenAndServe asks a new Server to begin accepting client connections.
    pub async fn ListenAndServe(&self) -> Result<()> {
        use tokio::net::TcpListener;
        let host = if self.opts.Hostname.is_empty() { "::".to_string() } else { self.opts.Hostname.clone() };
        let port = if self.opts.Port == 0 { 3000 } else { self.opts.Port };
        let bind = |h: &str| format!("{}:{}", if h.contains(':') { format!("[{}]", h) } else { h.to_string() }, port);
        let listener = match TcpListener::bind(bind(&host)).await {
            Ok(l) => l,
            // no IPv6 stack: fall back to all IPv4 interfaces
            Err(_) if self.opts.Hostname.is_empty() => TcpListener::bind(bind("0.0.0.0")).await?,
            Err(e) => return Err(e.into()),
        };
        *self.local.lock() = listener.local_addr().ok();
        let implicit = self.tls.is_some() && !self.opts.ExplicitFTPS;
        loop {
            let (stream, remote) = tokio::select! {
                _ = self.quit.cancelled() => return Ok(()),
                r = listener.accept() => match r {
                    Ok(x) => x,
                    Err(e) => {
                        self.opts.Logger.Print("", &format!("accept error: {}", e));
                        tokio::time::sleep(Duration::from_millis(50)).await;
                        continue;
                    }
                },
            };
            let (opts, tls, quit) = (self.opts.clone(), self.tls.clone(), self.quit.child_token());
            tokio::spawn(async move {
                let local = stream.local_addr().ok();
                let _ = stream.set_nodelay(true);
                let conn: FtpConn = if implicit {
                    match tls.clone().unwrap().accept(stream).await {
                        Ok(s) => Box::new(s),
                        Err(_) => return,
                    }
                } else {
                    Box::new(stream)
                };
                let mut s = FtpSession::new(opts, tls, conn, remote, local, implicit);
                tokio::select! {
                    _ = quit.cancelled() => {}
                    _ = s.run() => {}
                }
            });
        }
    }

    /// Shutdown will gracefully stop a server.
    pub async fn Shutdown(&self) -> Result<()> {
        self.quit.cancel();
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// FTP session (RFC 959 + RFC 2228 / 4217 TLS, RFC 2389 FEAT, RFC 3659 SIZE / MDTM / REST / MLSD, RFC 2428 EPSV / EPRT)
// ---------------------------------------------------------------------------------------------

trait FtpDuplex: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send {}
impl<T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send> FtpDuplex for T {}
type FtpConn = Box<dyn FtpDuplex>;

struct FtpSession {
    opts: Arc<Options>,
    tls: Option<tokio_rustls::TlsAcceptor>,
    ctl: FtpConn,
    rbuf: Vec<u8>,
    id: String,
    remote: std::net::SocketAddr,
    local: Option<std::net::SocketAddr>,
    user: String,
    loggedIn: bool,
    cwd: String,
    rnfr: Option<String>,
    rest: i64,
    pasv: Option<tokio::net::TcpListener>,
    active: Option<std::net::SocketAddr>,
    ctlTLS: bool,
    protP: bool,
}

// DataReader - the data connection as the io.Reader handed to Driver.PutFile.
struct FtpDataReader(FtpConn);

#[async_trait]
impl io::Reader for FtpDataReader {
    async fn Read(&mut self, p: &mut [u8]) -> Result<usize> {
        use tokio::io::AsyncReadExt;
        Ok(self.0.read(p).await?)
    }
}

// ftpClean - path.Clean of an absolute path.
fn ftpClean(p: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for s in p.split('/') {
        match s {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    format!("/{}", parts.join("/"))
}

impl FtpSession {
    fn new(opts: Arc<Options>, tls: Option<tokio_rustls::TlsAcceptor>, ctl: FtpConn, remote: std::net::SocketAddr, local: Option<std::net::SocketAddr>, ctlTLS: bool) -> FtpSession {
        FtpSession {
            opts,
            tls,
            ctl,
            rbuf: Vec::new(),
            id: uuid::Uuid::new_v4().simple().to_string(),
            remote,
            local,
            user: String::new(),
            loggedIn: false,
            cwd: "/".to_string(),
            rnfr: None,
            rest: 0,
            pasv: None,
            active: None,
            ctlTLS,
            protP: ctlTLS,
        }
    }

    fn ctx(&self, cmd: &str, param: &str) -> Context {
        Context {
            Sess: Arc::new(Session { id: self.id.clone(), remoteAddr: Addr(self.remote.to_string()), loginUser: self.user.clone(), isLogin: self.loggedIn }),
            Cmd: cmd.to_string(),
            Param: param.to_string(),
            Data: HashMap::new(),
        }
    }

    fn abs(&self, p: &str) -> String {
        if p.starts_with('/') {
            ftpClean(p)
        } else {
            ftpClean(&format!("{}/{}", self.cwd, p))
        }
    }

    async fn write(&mut self, s: &str) -> bool {
        use tokio::io::AsyncWriteExt;
        self.ctl.write_all(s.as_bytes()).await.is_ok() && self.ctl.flush().await.is_ok()
    }

    async fn reply(&mut self, code: u32, msg: &str) -> bool {
        self.opts.Logger.PrintResponse(&self.id, code as i32, msg);
        self.write(&format!("{} {}\r\n", code, msg)).await
    }

    // readLine - one command line (without the line ending); None when the peer is gone.
    async fn readLine(&mut self) -> Option<String> {
        use tokio::io::AsyncReadExt;
        loop {
            if let Some(i) = self.rbuf.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = self.rbuf.drain(..=i).collect();
                return Some(String::from_utf8_lossy(&line).trim_end_matches(|c| c == '\r' || c == '\n').to_string());
            }
            if self.rbuf.len() > 16 * 1024 {
                return None;
            }
            let mut b = [0u8; 4096];
            match self.ctl.read(&mut b).await {
                Ok(0) | Err(_) => return None,
                Ok(n) => self.rbuf.extend_from_slice(&b[..n]),
            }
        }
    }

    async fn run(&mut self) {
        let welcome = if self.opts.WelcomeMessage.is_empty() { "Welcome to the Go FTP Server".to_string() } else { self.opts.WelcomeMessage.clone() };
        if !self.reply(220, &welcome).await {
            return;
        }
        while let Some(line) = self.readLine().await {
            let (cmd, param) = match line.split_once(' ') {
                Some((c, p)) => (c.to_ascii_uppercase(), p.trim().to_string()),
                None => (line.to_ascii_uppercase(), String::new()),
            };
            if cmd.is_empty() {
                continue;
            }
            self.opts.Logger.PrintCommand(&self.id, &cmd, if cmd == "PASS" { "****" } else { &param });
            if !self.handle(&cmd, &param).await {
                return;
            }
        }
    }

    // handle - false ends the session.
    async fn handle(&mut self, cmd: &str, param: &str) -> bool {
        // commands allowed before login
        match cmd {
            "USER" => {
                if self.opts.ForceTLS && !self.ctlTLS {
                    return self.reply(530, "Must use TLS (AUTH TLS) before login").await;
                }
                self.user = param.to_string();
                self.loggedIn = false;
                return self.reply(331, "User name ok, password required").await;
            }
            "PASS" => {
                if self.user.is_empty() {
                    return self.reply(503, "Bad sequence of commands").await;
                }
                let ctx = self.ctx("PASS", "");
                return match self.opts.Driver.CheckPasswd(&ctx, &self.user.clone(), param).await {
                    Ok(true) => {
                        self.loggedIn = true;
                        self.reply(230, "Password ok, continue").await
                    }
                    _ => {
                        self.loggedIn = false;
                        self.reply(530, "Incorrect password, not logged in").await
                    }
                };
            }
            "QUIT" => {
                self.reply(221, "Goodbye.").await;
                return false;
            }
            "NOOP" => return self.reply(200, "OK").await,
            "SYST" => return self.reply(215, "UNIX Type: L8").await,
            "FEAT" => {
                let mut f = String::from("211-Extensions supported:\r\n SIZE\r\n MDTM\r\n REST STREAM\r\n UTF8\r\n MLSD\r\n EPSV\r\n");
                if self.tls.is_some() {
                    f.push_str(" AUTH TLS\r\n PBSZ\r\n PROT\r\n");
                }
                f.push_str("211 End\r\n");
                return self.write(&f).await;
            }
            "OPTS" => {
                return if param.to_ascii_uppercase().starts_with("UTF8") { self.reply(200, "UTF8 mode enabled").await } else { self.reply(501, "Option not supported").await };
            }
            "AUTH" => {
                let up = param.to_ascii_uppercase();
                let acceptor = if !self.ctlTLS && matches!(up.as_str(), "TLS" | "SSL" | "TLS-C") { self.tls.clone() } else { None };
                let acceptor = match acceptor {
                    Some(a) => a,
                    None => return self.reply(502, "TLS not supported").await,
                };
                if !self.reply(234, "AUTH command ok. Expecting TLS Negotiation.").await {
                    return false;
                }
                let plain = std::mem::replace(&mut self.ctl, Box::new(tokio::io::duplex(1).0));
                match acceptor.accept(plain).await {
                    Ok(s) => {
                        self.ctl = Box::new(s);
                        self.ctlTLS = true;
                        return true;
                    }
                    Err(_) => return false,
                }
            }
            "PBSZ" => return self.reply(200, "PBSZ=0").await,
            "PROT" => {
                return match param.to_ascii_uppercase().as_str() {
                    "P" if self.tls.is_some() => {
                        self.protP = true;
                        self.reply(200, "OK").await
                    }
                    "C" => {
                        self.protP = false;
                        self.reply(200, "OK").await
                    }
                    _ => self.reply(536, "Protection level not supported").await,
                };
            }
            _ => {}
        }
        if !self.loggedIn {
            return self.reply(530, "Not logged in").await;
        }
        match cmd {
            "TYPE" => self.reply(200, &format!("Type set to {}", param.to_ascii_uppercase())).await,
            "MODE" | "STRU" => self.reply(200, "OK").await,
            "PWD" | "XPWD" => {
                let m = format!("\"{}\" is the current directory", self.cwd.replace('"', "\"\""));
                self.reply(257, &m).await
            }
            "CWD" | "XCWD" => {
                let p = self.abs(param);
                let ctx = self.ctx("CWD", param);
                match self.opts.Driver.Stat(&ctx, &p).await {
                    Ok(fi) if fi.IsDir() => {
                        self.cwd = p.clone();
                        self.reply(250, &format!("Directory changed to {}", p)).await
                    }
                    Ok(_) => self.reply(550, "Not a directory").await,
                    Err(e) => self.reply(550, &format!("Action not taken: {}", e)).await,
                }
            }
            "CDUP" | "XCUP" => {
                self.cwd = self.abs("..");
                self.reply(250, &format!("Directory changed to {}", self.cwd.clone())).await
            }
            "MKD" | "XMKD" => {
                let p = self.abs(param);
                let ctx = self.ctx("MKD", param);
                match self.opts.Driver.MakeDir(&ctx, &p).await {
                    Ok(()) => self.reply(257, "Directory created").await,
                    Err(e) => self.reply(550, &format!("Action not taken: {}", e)).await,
                }
            }
            "RMD" | "XRMD" => {
                let p = self.abs(param);
                let ctx = self.ctx("RMD", param);
                match self.opts.Driver.DeleteDir(&ctx, &p).await {
                    Ok(()) => self.reply(250, "Directory deleted").await,
                    Err(e) => self.reply(550, &format!("Action not taken: {}", e)).await,
                }
            }
            "DELE" => {
                let p = self.abs(param);
                let ctx = self.ctx("DELE", param);
                match self.opts.Driver.DeleteFile(&ctx, &p).await {
                    Ok(()) => self.reply(250, "File deleted").await,
                    Err(e) => self.reply(550, &format!("Action not taken: {}", e)).await,
                }
            }
            "RNFR" => {
                let p = self.abs(param);
                let ctx = self.ctx("RNFR", param);
                match self.opts.Driver.Stat(&ctx, &p).await {
                    Ok(_) => {
                        self.rnfr = Some(p);
                        self.reply(350, "Requested file action pending further information.").await
                    }
                    Err(e) => self.reply(550, &format!("Action not taken: {}", e)).await,
                }
            }
            "RNTO" => {
                let from = match self.rnfr.take() {
                    Some(f) => f,
                    None => return self.reply(503, "Bad sequence of commands").await,
                };
                let to = self.abs(param);
                let ctx = self.ctx("RNTO", param);
                match self.opts.Driver.Rename(&ctx, &from, &to).await {
                    Ok(()) => self.reply(250, "File renamed").await,
                    Err(e) => self.reply(550, &format!("Action not taken: {}", e)).await,
                }
            }
            "SIZE" => {
                let p = self.abs(param);
                let ctx = self.ctx("SIZE", param);
                match self.opts.Driver.Stat(&ctx, &p).await {
                    Ok(fi) if !fi.IsDir() => self.reply(213, &fi.Size().to_string()).await,
                    Ok(_) => self.reply(550, "Not a regular file").await,
                    Err(e) => self.reply(550, &format!("Action not taken: {}", e)).await,
                }
            }
            "MDTM" => {
                let p = self.abs(param);
                let ctx = self.ctx("MDTM", param);
                match self.opts.Driver.Stat(&ctx, &p).await {
                    Ok(fi) => self.reply(213, &fi.ModTime().format("%Y%m%d%H%M%S").to_string()).await,
                    Err(e) => self.reply(550, &format!("Action not taken: {}", e)).await,
                }
            }
            "REST" => match param.parse::<i64>() {
                Ok(n) if n >= 0 => {
                    self.rest = n;
                    self.reply(350, &format!("Start transfer from {}", n)).await
                }
                _ => self.reply(501, "Invalid restart offset").await,
            },
            "PASV" | "EPSV" => self.enterPassive(cmd == "EPSV").await,
            "PORT" => {
                let v: Vec<u16> = param.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                if v.len() != 6 || v.iter().take(4).any(|x| *x > 255) {
                    return self.reply(501, "Syntax error in parameters").await;
                }
                let ip = std::net::Ipv4Addr::new(v[0] as u8, v[1] as u8, v[2] as u8, v[3] as u8);
                self.setActive(std::net::IpAddr::V4(ip), v[4] * 256 + v[5]).await
            }
            "EPRT" => {
                let f: Vec<&str> = param.split('|').collect();
                if f.len() < 4 {
                    return self.reply(501, "Syntax error in parameters").await;
                }
                match (f[2].parse::<std::net::IpAddr>(), f[3].parse::<u16>()) {
                    (Ok(ip), Ok(port)) => self.setActive(ip, port).await,
                    _ => self.reply(501, "Syntax error in parameters").await,
                }
            }
            "LIST" | "NLST" | "MLSD" => self.list(cmd, param).await,
            "RETR" => self.retr(param).await,
            "STOR" | "APPE" => self.stor(cmd, param).await,
            "ABOR" => self.reply(226, "Closing data connection").await,
            "ALLO" => self.reply(202, "Obsolete").await,
            _ => self.reply(502, "Command not implemented").await,
        }
    }

    async fn setActive(&mut self, ip: std::net::IpAddr, port: u16) -> bool {
        // refuse third-party (bounce) data connections
        if ip != self.remote.ip() {
            return self.reply(501, "Data connection address must match the client address").await;
        }
        self.pasv = None;
        self.active = Some(std::net::SocketAddr::new(ip, port));
        self.reply(200, "Connection established").await
    }

    async fn enterPassive(&mut self, extended: bool) -> bool {
        use tokio::net::TcpListener;
        self.active = None;
        let bindIP = self.local.map(|a| a.ip()).unwrap_or(std::net::IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED));
        let mut listener: Option<TcpListener> = None;
        if let Some((lo, hi)) = self.opts.PassivePorts.split_once('-').and_then(|(a, b)| Some((a.trim().parse::<u16>().ok()?, b.trim().parse::<u16>().ok()?))) {
            if lo <= hi {
                let span = (hi - lo) as u32 + 1;
                let start = (rand::random::<u32>() % span) as u16;
                for k in 0..span {
                    let port = lo + ((start as u32 + k) % span) as u16;
                    if let Ok(l) = TcpListener::bind((bindIP, port)).await {
                        listener = Some(l);
                        break;
                    }
                }
            }
        }
        let listener = match listener {
            Some(l) => l,
            None => match TcpListener::bind((bindIP, 0)).await {
                Ok(l) => l,
                Err(_) => return self.reply(425, "Can't open data connection").await,
            },
        };
        let port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
        self.pasv = Some(listener);
        if extended {
            return self.reply(229, &format!("Entering Extended Passive Mode (|||{}|)", port)).await;
        }
        let host: std::net::IpAddr = self.opts.PublicIP.parse().unwrap_or(bindIP);
        let o = match host {
            std::net::IpAddr::V4(v4) => v4.octets(),
            std::net::IpAddr::V6(_) => [127, 0, 0, 1],
        };
        self.reply(227, &format!("Entering Passive Mode ({},{},{},{},{},{})", o[0], o[1], o[2], o[3], port >> 8, port & 0xff)).await
    }

    // openData - the data connection announced by PASV / EPSV / PORT / EPRT (TLS wrapped after PROT P).
    async fn openData(&mut self) -> Result<FtpConn> {
        let stream = if let Some(l) = self.pasv.take() {
            let (s, peer) = tokio::time::timeout(Duration::from_secs(30), l.accept()).await.map_err(|_| anyhow!("data connection timeout"))??;
            if peer.ip() != self.remote.ip() {
                return Err(anyhow!("data connection from a different address"));
            }
            s
        } else if let Some(a) = self.active.take() {
            tokio::time::timeout(Duration::from_secs(30), tokio::net::TcpStream::connect(a)).await.map_err(|_| anyhow!("data connection timeout"))??
        } else {
            return Err(anyhow!("use PASV or PORT first"));
        };
        let _ = stream.set_nodelay(true);
        if self.protP {
            if let Some(t) = &self.tls {
                return Ok(Box::new(t.accept(stream).await?));
            }
        }
        Ok(Box::new(stream))
    }

    async fn list(&mut self, cmd: &str, param: &str) -> bool {
        use tokio::io::AsyncWriteExt;
        // ignore ls-style flags such as "-la"
        let arg = param.split_whitespace().filter(|w| !w.starts_with('-')).collect::<Vec<_>>().join(" ");
        let path = if arg.is_empty() { self.cwd.clone() } else { self.abs(&arg) };
        let ctx = self.ctx(cmd, param);
        let mut infos: Vec<Box<dyn FileInfo>> = Vec::new();
        // a file argument lists that single file
        let single = match self.opts.Driver.Stat(&ctx, &path).await {
            Ok(fi) if !fi.IsDir() => Some(fi),
            Ok(_) => None,
            Err(e) => {
                self.pasv = None;
                self.active = None;
                return self.reply(550, &format!("Action not taken: {}", e)).await;
            }
        };
        if let Some(fi) = single {
            infos.push(fi);
        } else if let Err(e) = self
            .opts
            .Driver
            .ListDir(&ctx, &path, &mut |fi: Box<dyn FileInfo>| -> Result<()> {
                infos.push(fi);
                Ok(())
            })
            .await
        {
            self.pasv = None;
            self.active = None;
            return self.reply(550, &format!("Action not taken: {}", e)).await;
        }
        let owner = self.opts.Perm.GetOwner(&path).unwrap_or_else(|_| "nobody".to_string());
        let group = self.opts.Perm.GetGroup(&path).unwrap_or_else(|_| "nobody".to_string());
        let now = crate::domain::kernel::gotime::Now();
        let mut out = String::new();
        for fi in &infos {
            match cmd {
                "NLST" => out.push_str(&format!("{}\r\n", fi.Name())),
                "MLSD" => out.push_str(&format!(
                    "type={};size={};modify={}; {}\r\n",
                    if fi.IsDir() { "dir" } else { "file" },
                    fi.Size(),
                    fi.ModTime().format("%Y%m%d%H%M%S"),
                    fi.Name()
                )),
                _ => {
                    let t = fi.ModTime();
                    // like ls: recent files show the time, older ones the year
                    let date = if now.signed_duration_since(*t).num_days().abs() < 180 { t.format("%b %e %H:%M") } else { t.format("%b %e  %Y") };
                    out.push_str(&format!("{} 1 {} {} {:>12} {} {}\r\n", fi.Mode().String(), owner, group, fi.Size(), date, fi.Name()));
                }
            }
        }
        if !self.reply(150, "Opening ASCII mode data connection for file list").await {
            return false;
        }
        let mut data = match self.openData().await {
            Ok(d) => d,
            Err(e) => return self.reply(425, &format!("Can't open data connection: {}", e)).await,
        };
        let sent = out.len();
        let ok = data.write_all(out.as_bytes()).await.is_ok() && data.shutdown().await.is_ok();
        drop(data);
        if ok {
            self.reply(226, &format!("Closing data connection, sent {} bytes", sent)).await
        } else {
            self.reply(426, "Connection closed; transfer aborted").await
        }
    }

    async fn retr(&mut self, param: &str) -> bool {
        use tokio::io::AsyncWriteExt;
        let path = self.abs(param);
        let ctx = self.ctx("RETR", param);
        let rest = std::mem::take(&mut self.rest);
        let (size, rc) = match self.opts.Driver.GetFile(&ctx, &path, rest).await {
            Ok(x) => x,
            Err(e) => {
                self.pasv = None;
                self.active = None;
                return self.reply(551, &format!("File not available: {}", e)).await;
            }
        };
        if !self.reply(150, &format!("Data transfer starting {} bytes", size)).await {
            return false;
        }
        let mut data = match self.openData().await {
            Ok(d) => d,
            Err(e) => {
                let _ = rc.Close();
                return self.reply(425, &format!("Can't open data connection: {}", e)).await;
            }
        };
        // ReadCloser.Read is a blocking call: run it on the blocking pool, one chunk at a time
        let rc: Arc<Box<dyn io::ReadCloser>> = Arc::new(rc);
        let mut total: u64 = 0;
        let mut failed = false;
        loop {
            let r = rc.clone();
            let chunk = tokio::task::spawn_blocking(move || -> Result<Vec<u8>> {
                let mut b = vec![0u8; 64 * 1024];
                let n = r.Read(&mut b)?;
                b.truncate(n);
                Ok(b)
            })
            .await;
            match chunk {
                Ok(Ok(b)) if b.is_empty() => break,
                Ok(Ok(b)) => {
                    if data.write_all(&b).await.is_err() {
                        failed = true;
                        break;
                    }
                    total += b.len() as u64;
                }
                _ => {
                    failed = true;
                    break;
                }
            }
        }
        let _ = rc.Close();
        let ok = !failed && data.shutdown().await.is_ok();
        drop(data);
        if ok {
            self.reply(226, &format!("Closing data connection, sent {} bytes", total)).await
        } else {
            self.reply(426, "Connection closed; transfer aborted").await
        }
    }

    async fn stor(&mut self, cmd: &str, param: &str) -> bool {
        let path = self.abs(param);
        let ctx = self.ctx(cmd, param);
        let rest = std::mem::take(&mut self.rest);
        // goftp passes -1 for a plain upload, the restart offset for REST and the current size for APPE
        let offset = if cmd == "APPE" {
            self.opts.Driver.Stat(&ctx, &path).await.map(|fi| fi.Size()).unwrap_or(0)
        } else if rest > 0 {
            rest
        } else {
            -1
        };
        if !self.reply(150, "Data transfer starting").await {
            return false;
        }
        let data = match self.openData().await {
            Ok(d) => d,
            Err(e) => return self.reply(425, &format!("Can't open data connection: {}", e)).await,
        };
        match self.opts.Driver.PutFile(&ctx, &path, Box::new(FtpDataReader(data)), offset).await {
            Ok(n) => self.reply(226, &format!("OK, received {} bytes", n)).await,
            Err(e) => self.reply(450, &format!("error during transfer: {}", e)).await,
        }
    }
}

#[cfg(test)]
mod server_tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    struct TInfo {
        name: String,
        size: i64,
        dir: bool,
    }

    impl FileInfo for TInfo {
        fn Name(&self) -> String {
            self.name.clone()
        }
        fn Size(&self) -> i64 {
            self.size
        }
        fn Mode(&self) -> os::FileMode {
            os::FileMode(if self.dir { (1u32 << 31) | 0o777 } else { 0o777 })
        }
        fn ModTime(&self) -> crate::domain::kernel::gotime::Time {
            crate::domain::kernel::gotime::Now()
        }
        fn IsDir(&self) -> bool {
            self.dir
        }
        fn Sys(&self) -> Option<Box<dyn std::any::Any>> {
            None
        }
    }

    // In-memory driver: files and directories keyed by absolute path.
    #[derive(Default)]
    struct MemDriver {
        files: parking_lot::Mutex<std::collections::BTreeMap<String, Vec<u8>>>,
        dirs: parking_lot::Mutex<std::collections::BTreeSet<String>>,
    }

    struct MemReader(parking_lot::Mutex<std::io::Cursor<Vec<u8>>>);

    impl io::ReadCloser for MemReader {
        fn Read(&self, p: &mut [u8]) -> Result<usize> {
            Ok(std::io::Read::read(&mut *self.0.lock(), p)?)
        }
        fn Close(&self) -> Result<()> {
            Ok(())
        }
    }

    #[async_trait]
    impl Driver for MemDriver {
        async fn Stat(&self, _: &Context, path: &str) -> Result<Box<dyn FileInfo>> {
            let name = path.rsplit('/').next().unwrap_or("").to_string();
            if path == "/" || self.dirs.lock().contains(path) {
                return Ok(Box::new(TInfo { name, size: 0, dir: true }));
            }
            match self.files.lock().get(path) {
                Some(b) => Ok(Box::new(TInfo { name, size: b.len() as i64, dir: false })),
                None => Err(anyhow!("no such file")),
            }
        }
        async fn ListDir(&self, _: &Context, path: &str, callback: &mut (dyn FnMut(Box<dyn FileInfo>) -> Result<()> + Send)) -> Result<()> {
            let prefix = if path == "/" { "/".to_string() } else { format!("{}/", path) };
            for d in self.dirs.lock().iter() {
                if let Some(n) = d.strip_prefix(&prefix) {
                    if !n.contains('/') {
                        callback(Box::new(TInfo { name: n.to_string(), size: 0, dir: true }))?;
                    }
                }
            }
            for (f, b) in self.files.lock().iter() {
                if let Some(n) = f.strip_prefix(&prefix) {
                    if !n.contains('/') {
                        callback(Box::new(TInfo { name: n.to_string(), size: b.len() as i64, dir: false }))?;
                    }
                }
            }
            Ok(())
        }
        async fn DeleteDir(&self, _: &Context, path: &str) -> Result<()> {
            self.dirs.lock().remove(path).then_some(()).ok_or_else(|| anyhow!("no such directory"))
        }
        async fn DeleteFile(&self, _: &Context, path: &str) -> Result<()> {
            self.files.lock().remove(path).map(|_| ()).ok_or_else(|| anyhow!("no such file"))
        }
        async fn Rename(&self, _: &Context, from: &str, to: &str) -> Result<()> {
            let b = self.files.lock().remove(from).ok_or_else(|| anyhow!("no such file"))?;
            self.files.lock().insert(to.to_string(), b);
            Ok(())
        }
        async fn MakeDir(&self, _: &Context, path: &str) -> Result<()> {
            self.dirs.lock().insert(path.to_string());
            Ok(())
        }
        async fn GetFile(&self, _: &Context, path: &str, offset: i64) -> Result<(i64, Box<dyn io::ReadCloser>)> {
            let b = self.files.lock().get(path).cloned().ok_or_else(|| anyhow!("no such file"))?;
            let tail = b[(offset as usize).min(b.len())..].to_vec();
            Ok((tail.len() as i64, Box::new(MemReader(parking_lot::Mutex::new(std::io::Cursor::new(tail))))))
        }
        async fn PutFile(&self, _: &Context, path: &str, mut data: Box<dyn io::Reader>, _offset: i64) -> Result<i64> {
            let mut all = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                let n = data.Read(&mut buf).await?;
                if n == 0 {
                    break;
                }
                all.extend_from_slice(&buf[..n]);
            }
            let n = all.len() as i64;
            self.files.lock().insert(path.to_string(), all);
            Ok(n)
        }
        async fn CheckPasswd(&self, _: &Context, username: &str, password: &str) -> Result<bool> {
            Ok(username == "alice" && password == "secret")
        }
    }

    struct Ctl {
        s: tokio::net::TcpStream,
        buf: Vec<u8>,
    }

    impl Ctl {
        // reads one (possibly multi-line) reply; returns its final line
        async fn reply(&mut self) -> String {
            loop {
                if let Some(i) = self.buf.iter().position(|b| *b == b'\n') {
                    let line: Vec<u8> = self.buf.drain(..=i).collect();
                    let l = String::from_utf8_lossy(&line).trim_end().to_string();
                    if l.len() >= 4 && l.as_bytes()[3] == b' ' {
                        return l;
                    }
                    continue;
                }
                let mut b = [0u8; 1024];
                let n = self.s.read(&mut b).await.unwrap();
                assert!(n > 0, "control connection closed");
                self.buf.extend_from_slice(&b[..n]);
            }
        }
        async fn cmd(&mut self, c: &str) -> String {
            self.s.write_all(format!("{}\r\n", c).as_bytes()).await.unwrap();
            self.reply().await
        }
        async fn pasv(&mut self) -> tokio::net::TcpStream {
            let r = self.cmd("PASV").await;
            assert!(r.starts_with("227"), "{}", r);
            let nums: Vec<u16> = r[r.find('(').unwrap() + 1..r.find(')').unwrap()].split(',').map(|x| x.parse().unwrap()).collect();
            tokio::net::TcpStream::connect(("127.0.0.1", nums[4] * 256 + nums[5])).await.unwrap()
        }
    }

    #[tokio::test]
    async fn sessionFlow() {
        let port = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let drv = Arc::new(MemDriver::default());
        struct Shared(Arc<MemDriver>);
        // the server owns a Box<dyn Driver>: delegate to the shared in-memory driver
        #[async_trait]
        impl Driver for Shared {
            async fn Stat(&self, c: &Context, p: &str) -> Result<Box<dyn FileInfo>> {
                self.0.Stat(c, p).await
            }
            async fn ListDir(&self, c: &Context, p: &str, cb: &mut (dyn FnMut(Box<dyn FileInfo>) -> Result<()> + Send)) -> Result<()> {
                self.0.ListDir(c, p, cb).await
            }
            async fn DeleteDir(&self, c: &Context, p: &str) -> Result<()> {
                self.0.DeleteDir(c, p).await
            }
            async fn DeleteFile(&self, c: &Context, p: &str) -> Result<()> {
                self.0.DeleteFile(c, p).await
            }
            async fn Rename(&self, c: &Context, a: &str, b: &str) -> Result<()> {
                self.0.Rename(c, a, b).await
            }
            async fn MakeDir(&self, c: &Context, p: &str) -> Result<()> {
                self.0.MakeDir(c, p).await
            }
            async fn GetFile(&self, c: &Context, p: &str, o: i64) -> Result<(i64, Box<dyn io::ReadCloser>)> {
                self.0.GetFile(c, p, o).await
            }
            async fn PutFile(&self, c: &Context, p: &str, d: Box<dyn io::Reader>, o: i64) -> Result<i64> {
                self.0.PutFile(c, p, d, o).await
            }
            async fn CheckPasswd(&self, c: &Context, u: &str, p: &str) -> Result<bool> {
                self.0.CheckPasswd(c, u, p).await
            }
        }
        let srv = Arc::new(NewServer(Options { Driver: Box::new(Shared(drv.clone())), Hostname: "127.0.0.1".to_string(), Port: port as i32, ..Default::default() }).unwrap());
        let s2 = srv.clone();
        let task = tokio::spawn(async move { s2.ListenAndServe().await });
        let mut c = loop {
            match tokio::net::TcpStream::connect(("127.0.0.1", port)).await {
                Ok(s) => break Ctl { s, buf: Vec::new() },
                Err(_) => tokio::time::sleep(Duration::from_millis(20)).await,
            }
        };
        assert!(c.reply().await.starts_with("220"));
        assert!(c.cmd("PWD").await.starts_with("530")); // not logged in
        assert!(c.cmd("USER alice").await.starts_with("331"));
        assert!(c.cmd("PASS wrong").await.starts_with("530"));
        assert!(c.cmd("USER alice").await.starts_with("331"));
        assert!(c.cmd("PASS secret").await.starts_with("230"));
        assert_eq!(c.cmd("PWD").await, "257 \"/\" is the current directory");
        assert!(c.cmd("MKD docs").await.starts_with("257"));
        assert!(c.cmd("CWD docs").await.starts_with("250"));

        // upload
        let mut d = c.pasv().await;
        assert!(c.cmd("STOR hello.txt").await.starts_with("150"));
        d.write_all(b"hello ftp world").await.unwrap();
        d.shutdown().await.unwrap();
        drop(d);
        assert!(c.reply().await.starts_with("226"));
        assert_eq!(drv.files.lock().get("/docs/hello.txt").unwrap(), b"hello ftp world");
        assert_eq!(c.cmd("SIZE hello.txt").await, "213 15");

        // listing
        let mut d = c.pasv().await;
        assert!(c.cmd("LIST").await.starts_with("150"));
        let mut listing = String::new();
        d.read_to_string(&mut listing).await.unwrap();
        assert!(c.reply().await.starts_with("226"));
        assert!(listing.contains("-rwxrwxrwx") && listing.contains("hello.txt") && listing.contains("15"), "{}", listing);

        // download from an offset
        assert!(c.cmd("REST 6").await.starts_with("350"));
        let mut d = c.pasv().await;
        assert!(c.cmd("RETR hello.txt").await.starts_with("150"));
        let mut body = Vec::new();
        d.read_to_end(&mut body).await.unwrap();
        assert!(c.reply().await.starts_with("226"));
        assert_eq!(body, b"ftp world");

        // rename / delete / errors
        assert!(c.cmd("RNFR hello.txt").await.starts_with("350"));
        assert!(c.cmd("RNTO renamed.txt").await.starts_with("250"));
        assert!(c.cmd("SIZE hello.txt").await.starts_with("550"));
        assert!(c.cmd("DELE renamed.txt").await.starts_with("250"));
        assert!(c.cmd("CWD ..").await.starts_with("250"));
        assert!(c.cmd("RMD docs").await.starts_with("250"));
        assert!(c.cmd("BOGUS").await.starts_with("502"));
        assert!(c.cmd("QUIT").await.starts_with("221"));

        srv.Shutdown().await.unwrap();
        task.await.unwrap().unwrap();
    }
}
