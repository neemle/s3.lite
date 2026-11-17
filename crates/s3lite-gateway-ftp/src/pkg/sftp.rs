//! pkg shim `sftp` -- pkg/sftp (v3.16.1, sftp.go)
//!
//! SFTP server front end: `NewServer` validates the options and binds the listener (a port in use fails here, as in Go),
//! `Listen` logs `SFTP Server listening on <host:port>` and accepts connections until `ShutDown`; every accepted connection
//! performs the SSH handshake within `SSHHandshakeDeadline` (default 2 minutes) and each "session" channel that requests the
//! "sftp" subsystem is handed to `Options::HandleSFTPSession`. The SSH transport itself lives in `pkg::ssh_server` (russh).
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use crate::prelude::*;
use super::ssh_server as ssh;
use std::fmt;
use std::ops::ControlFlow;
use std::sync::atomic::{AtomicBool, Ordering};

/// LogType - the kind of event being logged (a string in Go: `type LogType string`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct LogType(pub &'static str);

/// ServerStarted is logged when the SFTP server is first launched.
pub const ServerStarted: LogType = LogType("server-started");
/// ChannelNotSession is logged when the SFTP receives a request for a new channel which is NOT of type 'session'.
pub const ChannelNotSession: LogType = LogType("channel-not-session");
/// AcceptNetworkError is logged when there is an error accepting network connections within the listener.
pub const AcceptNetworkError: LogType = LogType("accept-network-error");
/// SSHKeyExchangeError is logged when there is an error performing a key exchange between the SFTP client and server.
pub const SSHKeyExchangeError: LogType = LogType("ssh-key-exchange-error");
/// AcceptChannelError is logged when there is an error while trying to accept the new request channel.
pub const AcceptChannelError: LogType = LogType("accept-channel-error");

impl Default for LogType {
    fn default() -> Self {
        LogType("")
    }
}

impl fmt::Display for LogType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Errors returned by `NewServer` (the sentinel values of sftp.go).
pub fn ErrMissingConnectionHandlerFunction() -> Error {
    anyhow!("new connection handler is not defined")
}
pub fn ErrMissingSSHConfig() -> Error {
    anyhow!("ssh Config is not defined")
}
pub fn ErrMissingLoggerInterface() -> Error {
    anyhow!("logger interface is not defined")
}
pub fn ErrInvalidPort() -> Error {
    anyhow!("port must not be 0 or bigger then 65535")
}

/// Logger - receives the server's log events.
pub trait Logger: Send + Sync {
    fn Info(&self, tag: LogType, msg: &str);
    fn Error(&self, tag: LogType, err: &Error);
}

/// Handler invoked for every authenticated SFTP session.
pub use ssh::SessionHandler;

/// BeforeHandle runs before `HandleSFTPSession` and before error checking of `Accept`; false drops the connection.
pub type BeforeHandleFn = Arc<dyn Fn(Option<&std::net::SocketAddr>, Option<&std::io::Error>) -> bool + Send + Sync>;

/// Options - SFTP server options.
#[derive(Clone, Default)]
pub struct Options {
    // Port is the TCP port to listen on.
    pub Port: i32,
    // PublicIP is the IP address to listen on (empty: all interfaces).
    pub PublicIP: String,
    pub Logger: Option<Arc<dyn Logger>>,
    pub SSHConfig: Option<Arc<ssh::SshConfig>>,
    // ConnectionKeepAlive controls how long the connection keep-alive duration is set to.
    pub ConnectionKeepAlive: Duration,
    // SSHHandshakeDeadline controls the time the ssh session has to complete its handshake.
    pub SSHHandshakeDeadline: Duration,
    pub BeforeHandle: Option<BeforeHandleFn>,
    // HandleSFTPSession is executed when a new SFTP session is requested.
    pub HandleSFTPSession: Option<SessionHandler>,
}

/// Server - SFTP server.
pub struct Server {
    publicIP: String,
    port: i32,
    sshConfig: Arc<ssh::SshConfig>,
    sshHandshakeDeadline: Duration,
    beforeHandle: Option<BeforeHandleFn>,
    handleSFTPSession: SessionHandler,
    logger: Arc<dyn Logger>,
    listener: parking_lot::Mutex<Option<std::net::TcpListener>>,
    closed: AtomicBool,
    shutdown: tokio::sync::Notify,
}

// net.JoinHostPort
fn joinHostPort(host: &str, port: i32) -> String {
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

// listenTCP - net.Listen("tcp", host:port): an empty host listens on all interfaces (dual stack when IPv6 is available).
fn listenTCP(host: &str, port: i32, keepAlive: Duration) -> std::io::Result<std::net::TcpListener> {
    use socket2::{Domain, Protocol, Socket, Type};
    let (domain, addr): (Domain, std::net::SocketAddr) = if host.is_empty() {
        (Domain::IPV6, std::net::SocketAddr::from(([0u16; 8], port as u16)))
    } else {
        let ip: std::net::IpAddr = host.parse().map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, format!("lookup {host}: no such host")))?;
        (if ip.is_ipv4() { Domain::IPV4 } else { Domain::IPV6 }, std::net::SocketAddr::new(ip, port as u16))
    };
    let sock = match Socket::new(domain, Type::STREAM, Some(Protocol::TCP)) {
        Ok(s) => s,
        Err(_) if host.is_empty() => return listenTCP("0.0.0.0", port, keepAlive),
        Err(e) => return Err(e),
    };
    sock.set_reuse_address(true)?;
    if host.is_empty() {
        let _ = sock.set_only_v6(false);
    }
    sock.bind(&addr.into())?;
    sock.listen(1024)?;
    sock.set_nonblocking(true)?;
    if !keepAlive.is_zero() {
        let _ = sock.set_tcp_keepalive(&socket2::TcpKeepalive::new().with_time(keepAlive));
    }
    Ok(sock.into())
}

// goListenError - the text of a failed net.Listen: "bind: address already in use", "bind: permission denied", ...
fn goListenError(e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::AddrInUse => "bind: address already in use".to_string(),
        std::io::ErrorKind::PermissionDenied => "bind: permission denied".to_string(),
        std::io::ErrorKind::AddrNotAvailable => "bind: cannot assign requested address".to_string(),
        _ => e.to_string().split(" (os error").next().unwrap_or("").to_lowercase(),
    }
}

/// NewServer - validates the options and creates a new SFTP server listening on `PublicIP:Port`.
///
/// It is recommended to use (2*time.Minute) as the SSHHandshakeDeadline, the default deadline of OpenSSH servers/clients.
pub fn NewServer(mut options: Options) -> Result<Server> {
    let handler = options.HandleSFTPSession.take().ok_or_else(ErrMissingConnectionHandlerFunction)?;
    let sshConfig = options.SSHConfig.take().ok_or_else(ErrMissingSSHConfig)?;
    let logger = options.Logger.take().ok_or_else(ErrMissingLoggerInterface)?;
    if options.Port < 1 || options.Port > 65535 {
        return Err(ErrInvalidPort());
    }
    if options.SSHHandshakeDeadline.is_zero() {
        options.SSHHandshakeDeadline = Duration::from_mins(2);
    }
    let listener = listenTCP(&options.PublicIP, options.Port, options.ConnectionKeepAlive)
        .map_err(|e| {
            // the text of Go's *net.OpError; the io error stays reachable for logger::ErrorToErr (EADDRINUSE, EACCES)
            let text = format!("listen tcp {}: {}", joinHostPort(&options.PublicIP, options.Port), goListenError(&e));
            Error::new(e).context(text)
        })?;
    Ok(Server {
        publicIP: options.PublicIP,
        port: options.Port,
        sshConfig,
        sshHandshakeDeadline: options.SSHHandshakeDeadline,
        beforeHandle: options.BeforeHandle,
        handleSFTPSession: handler,
        logger,
        listener: parking_lot::Mutex::new(Some(listener)),
        closed: AtomicBool::new(false),
        shutdown: tokio::sync::Notify::new(),
    })
}

impl Server {
    /// ShutDown - calls the cancel context and shuts down the SFTP server (Listen returns Ok(())).
    pub fn ShutDown(&self) -> Result<()> {
        self.closed.store(true, Ordering::SeqCst);
        self.shutdown.notify_waiters();
        self.listener.lock().take();
        Ok(())
    }

    /// Close - alias kept for the callers of the previous shim.
    pub fn Close(&self) {
        let _ = self.ShutDown();
    }

    /// Listen - starts the SFTP server: accepts connections until the server is shut down or the listener fails.
    pub async fn Listen(&self) -> Result<()> {
        self.logger.Info(ServerStarted, &format!("SFTP Server listening on {}", joinHostPort(&self.publicIP, self.port)));
        let Some(std_l) = self.listener.lock().take() else { return Ok(()) };
        let listener = tokio::net::TcpListener::from_std(std_l)?;
        // One `Notified` for the whole loop, enabled before the `closed` check: `notify_waiters` only wakes futures that
        // exist, so a ShutDown that lands between two loop iterations (right after an accept) must not be lost, or
        // Listen would wait in accept forever.
        let shutdown = self.shutdown.notified();
        tokio::pin!(shutdown);
        loop {
            shutdown.as_mut().enable();
            if self.closed.load(Ordering::SeqCst) {
                return Ok(());
            }
            let accepted = tokio::select! {
                r = listener.accept() => r,
                _ = shutdown.as_mut() => return Ok(()),
            };
            if let ControlFlow::Break(done) = self.handleAccepted(accepted) {
                return done;
            }
        }
    }

    // handleAccepted serves one accepted connection; Break ends the accept loop with the result of Listen.
    fn handleAccepted(&self, accepted: std::io::Result<(tokio::net::TcpStream, std::net::SocketAddr)>) -> ControlFlow<Result<()>> {
        if !self.admit(&accepted) {
            return ControlFlow::Continue(());
        }
        match accepted {
            Ok((stream, remote)) => {
                self.spawnConn(stream, remote);
                ControlFlow::Continue(())
            }
            Err(err) => self.acceptFailure(err),
        }
    }

    // acceptFailure: a closed server ends Listen cleanly, a timed out accept is logged and the loop goes on, any other
    // error ends Listen.
    fn acceptFailure(&self, err: std::io::Error) -> ControlFlow<Result<()>> {
        if self.closed.load(Ordering::SeqCst) {
            return ControlFlow::Break(Ok(()));
        }
        if err.kind() == std::io::ErrorKind::TimedOut {
            self.logger.Error(AcceptNetworkError, &anyhow!("error accepting connections: {err}"));
            return ControlFlow::Continue(());
        }
        ControlFlow::Break(Err(err.into()))
    }

    // BeforeHandle hook: false drops the accepted connection (Go closes it and continues).
    fn admit(&self, accepted: &std::io::Result<(tokio::net::TcpStream, std::net::SocketAddr)>) -> bool {
        self.beforeHandle.as_ref().is_none_or(|f| match accepted {
                Ok((_, remote)) => f(Some(remote), None),
                Err(e) => f(None, Some(e)),
            })
    }

    fn spawnConn(&self, stream: tokio::net::TcpStream, remote: std::net::SocketAddr) {
        let ctx = ConnCtx {
            cfg: self.sshConfig.clone(),
            deadline: self.sshHandshakeDeadline,
            logger: self.logger.clone(),
            handler: self.handleSFTPSession.clone(),
        };
        tokio::spawn(async move {
            handleConnection(stream, remote, ctx).await;
        });
    }
}

// ConnCtx - what one accepted connection needs from the server
struct ConnCtx {
    cfg: Arc<ssh::SshConfig>,
    deadline: Duration,
    logger: Arc<dyn Logger>,
    handler: SessionHandler,
}

// handleConnection performs the SSH handshake on an accepted connection (within the handshake deadline) and serves its
// channels: only "session" channels are accepted, only the "subsystem" request with the payload "sftp" is answered with
// success and starts the session handler; every other channel type / request is rejected.
async fn handleConnection(stream: tokio::net::TcpStream, remote: std::net::SocketAddr, ctx: ConnCtx) {
    // the handshake deadline covers the key exchange and the authentication only (conn.SetDeadline is cleared after)
    let serve = ssh::serve_connection(stream, remote, ctx.cfg, ctx.deadline, ctx.handler);
    if let Err(err) = serve.await {
        ctx.logger.Error(SSHKeyExchangeError, &err);
    }
}
