//! silo-pkg shim `sftp` (owner: G5) -- github.com/pgsty/silo-pkg/v3/sftp
//!
//! SFTP server front end: listens on a TCP address, performs the SSH handshake with the supplied
//! `ssh::ServerConfig` and hands every accepted SFTP channel to `Options::HandleSFTPSession`.
//! The accept loop is real; the SSH transport (`vendor::ssh`) has no backend yet, so the per-connection
//! handshake reports an error through the logger.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use crate::vendor::ssh;
use std::sync::atomic::{AtomicBool, Ordering};

/// LogType - the kind of event being logged.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, PartialOrd, Ord)]
pub struct LogType(pub u8);

/// AcceptNetworkError - the listener failed to accept a connection (e.g. out of file descriptors).
pub const AcceptNetworkError: LogType = LogType(1);
/// AcceptChannelError - an SSH channel could not be accepted.
pub const AcceptChannelError: LogType = LogType(2);
/// SSHKeyExchangeError - the SSH handshake / key exchange failed.
pub const SSHKeyExchangeError: LogType = LogType(3);

impl fmt::Display for LogType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match *self {
            AcceptNetworkError => "AcceptNetworkError",
            AcceptChannelError => "AcceptChannelError",
            SSHKeyExchangeError => "SSHKeyExchangeError",
            _ => "Unknown",
        };
        write!(f, "{}", s)
    }
}
use std::fmt;

/// Logger - receives the server's log events.
pub trait Logger: Send + Sync {
    fn Info(&self, tag: LogType, msg: &str);
    fn Error(&self, tag: LogType, err: &Error);
}

struct nopLogger;

impl Logger for nopLogger {
    fn Info(&self, tag: LogType, msg: &str) {}
    fn Error(&self, tag: LogType, err: &Error) {}
}

/// Handler invoked for every authenticated SFTP session.
pub type SessionHandler = Arc<dyn Fn(ssh::Channel, Arc<ssh::ServerConn>) + Send + Sync>;

/// Options - SFTP server options.
#[derive(Clone)]
pub struct Options {
    // PublicIP is the IP address to listen on (empty: all interfaces).
    pub PublicIP: String,
    // Port is the TCP port to listen on.
    pub Port: i32,
    // SSHHandshakeDeadline bounds the SSH handshake of a connection.
    pub SSHHandshakeDeadline: Duration,
    pub Logger: Arc<dyn Logger>,
    pub SSHConfig: Arc<ssh::ServerConfig>,
    pub HandleSFTPSession: SessionHandler,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            PublicIP: String::new(),
            Port: 0,
            SSHHandshakeDeadline: Duration::from_secs(0),
            Logger: Arc::new(nopLogger),
            SSHConfig: Arc::new(ssh::ServerConfig::default()),
            HandleSFTPSession: Arc::new(|channel: ssh::Channel, sconn: Arc<ssh::ServerConn>| {}),
        }
    }
}

/// Server - SFTP server.
pub struct Server {
    opts: Options,
    closed: AtomicBool,
    shutdown: tokio::sync::Notify,
}

/// NewServer - validates the options and creates a new SFTP server.
pub fn NewServer(opts: Options) -> Result<Server> {
    if opts.Port < 0 || opts.Port > 65535 {
        return Err(anyhow!("invalid sftp port {}", opts.Port));
    }
    Ok(Server { opts, closed: AtomicBool::new(false), shutdown: tokio::sync::Notify::new() })
}

impl Server {
    /// Close - stops the server; Listen returns Ok(()).
    pub fn Close(&self) {
        self.closed.store(true, Ordering::SeqCst);
        self.shutdown.notify_waiters();
    }

    /// Listen - accepts connections until the server is closed or the listener fails unrecoverably.
    pub async fn Listen(&self) -> Result<()> {
        let addr = if self.opts.PublicIP.contains(':') {
            format!("[{}]:{}", self.opts.PublicIP, self.opts.Port)
        } else {
            format!("{}:{}", self.opts.PublicIP, self.opts.Port)
        };
        let listener = tokio::net::TcpListener::bind(&addr).await?;

        loop {
            if self.closed.load(Ordering::SeqCst) {
                return Ok(());
            }
            let accepted = tokio::select! {
                r = listener.accept() => r,
                _ = self.shutdown.notified() => return Ok(()),
            };
            let (stream, remote) = match accepted {
                Ok(v) => v,
                Err(err) => {
                    use std::io::ErrorKind;
                    // Recoverable errors (fd exhaustion, aborted connection...) are logged and retried.
                    let recoverable = matches!(err.kind(), ErrorKind::ConnectionAborted | ErrorKind::ConnectionReset | ErrorKind::Interrupted | ErrorKind::WouldBlock | ErrorKind::TimedOut)
                        || err.raw_os_error().is_some();
                    self.opts.Logger.Error(AcceptNetworkError, &anyhow::Error::new(err));
                    if recoverable {
                        tokio::time::sleep(Duration::from_millis(50)).await;
                        continue;
                    }
                    return Err(anyhow!("sftp listener failed"));
                }
            };

            let opts = self.opts.clone();
            tokio::spawn(async move {
                if let Err(err) = serveConn(opts.clone(), stream, remote).await {
                    opts.Logger.Error(SSHKeyExchangeError, &err);
                }
            });
        }
    }
}

// serveConn performs the SSH handshake on an accepted connection and serves its SFTP channels.
async fn serveConn(opts: Options, stream: tokio::net::TcpStream, remote: std::net::SocketAddr) -> Result<()> {
    // TODO(port): ssh.NewServerConn(conn, SSHConfig) within SSHHandshakeDeadline, then accept "session" channels,
    // answer the "subsystem sftp" request and invoke opts.HandleSFTPSession(channel, sconn).
    // vendor::ssh has no transport backend yet.
    drop(stream);
    Err(anyhow!("ssh transport not implemented (connection from {} dropped)", remote))
}
