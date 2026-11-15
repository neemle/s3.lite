//! PORT OF go-src/internal/http/listener.go (194 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::internal::deadlineconn;

// ---- stand-ins for Go's syscall.RawConn / net.ListenConfig ----

// RawConn - stand-in for syscall.RawConn: the raw socket descriptor (fd on unix, SOCKET on windows).
pub type RawConn = i64;

// ControlFn - stand-in for net.ListenConfig.Control / net.Dialer.Control
// func(network, address string, c syscall.RawConn) error
pub type ControlFn = Arc<dyn Fn(&str, &str, RawConn) -> Result<()> + Send + Sync>;

#[cfg(unix)]
pub fn raw_conn_of(s: &tokio::net::TcpSocket) -> RawConn {
    use std::os::fd::AsRawFd;
    s.as_raw_fd() as i64
}

#[cfg(windows)]
pub fn raw_conn_of(s: &tokio::net::TcpSocket) -> RawConn {
    use std::os::windows::io::AsRawSocket;
    s.as_raw_socket() as i64
}

// net_ListenConfig_Listen - stand-in for (&net.ListenConfig{Control: control}).Listen(ctx, "tcp", address)
pub async fn net_ListenConfig_Listen(control: Option<&ControlFn>, network: &str, address: &str) -> Result<tokio::net::TcpListener> {
    // Go's net.Listen treats an empty host (":9000") as the wildcard address (dual-stack when IPv6 is
    // available); the system resolver rejects an empty host, so spell the wildcards out.
    let addrs: Vec<std::net::SocketAddr> = match address.strip_prefix(':').map(|p| p.parse::<u16>()) {
        Some(Ok(port)) => vec![
            std::net::SocketAddr::from((std::net::Ipv6Addr::UNSPECIFIED, port)),
            std::net::SocketAddr::from((std::net::Ipv4Addr::UNSPECIFIED, port)),
        ],
        _ => tokio::net::lookup_host(address.to_string()).await?.collect(),
    };
    if addrs.is_empty() {
        return Err(anyhow!("listen {} {}: no suitable address found", network, address));
    }
    let mut last: Option<Error> = None;
    for addr in addrs {
        let r: Result<tokio::net::TcpListener> = (|| {
            let sock = if addr.is_ipv4() { tokio::net::TcpSocket::new_v4()? } else { tokio::net::TcpSocket::new_v6()? };
            sock.set_reuseaddr(true)?;
            if let Some(c) = control {
                let _ = c(network, address, raw_conn_of(&sock));
            }
            sock.bind(addr)?;
            Ok(sock.listen(1024)?)
        })();
        match r {
            Ok(l) => return Ok(l),
            Err(e) => last = Some(e),
        }
    }
    Err(last.unwrap())
}

// IdleState - the deadline settings of one accepted connection, shared between the connection itself (which is
// owned by the HTTP server once accepted) and the IdleHandle the ConnState callbacks keep.
pub struct IdleState {
    readDeadlineStrict: std::sync::atomic::AtomicBool,
    resetRead: std::sync::atomic::AtomicBool,
    strictReadNs: std::sync::atomic::AtomicU64, // absolute read limit while waiting for a request (StateNew / StateIdle)
    readNs: std::sync::atomic::AtomicU64,       // rolling read limit while a request is being served (StateActive)
    writeNs: std::sync::atomic::AtomicU64,      // rolling write limit
}

// IdleHandle - what net/http hands to ConnState callbacks as net.Conn (the *deadlineconn.DeadlineConn in Go).
#[derive(Clone)]
pub struct IdleHandle(Arc<IdleState>);

impl IdleHandle {
    // SetReadDeadlineStrict controls whether idle renewal may extend an explicit deadline: strict = one absolute
    // deadline for the next read to make progress (armed from now), otherwise every read that makes progress
    // re-arms the idle limit.
    pub fn SetReadDeadlineStrict(&self, strict: bool) {
        self.0.readDeadlineStrict.store(strict, std::sync::atomic::Ordering::SeqCst);
        self.0.resetRead.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    // ClearTimeouts removes every deadline of the connection (it was taken over by another protocol).
    pub fn ClearTimeouts(&self) {
        use std::sync::atomic::Ordering::SeqCst;
        self.0.strictReadNs.store(0, SeqCst);
        self.0.readNs.store(0, SeqCst);
        self.0.writeNs.store(0, SeqCst);
        self.0.readDeadlineStrict.store(false, SeqCst);
        self.0.resetRead.store(true, SeqCst);
    }

    // SetTimeouts - http.Server IdleTimeout / ReadTimeout / WriteTimeout (zero keeps the listener's setting).
    pub fn SetTimeouts(&self, idle: Duration, read: Duration, write: Duration) {
        use std::sync::atomic::Ordering::SeqCst;
        if !idle.is_zero() {
            self.0.strictReadNs.store(idle.as_nanos() as u64, SeqCst);
        }
        if !read.is_zero() {
            self.0.readNs.store(read.as_nanos() as u64, SeqCst);
        }
        if !write.is_zero() {
            self.0.writeNs.store(write.as_nanos() as u64, SeqCst);
        }
    }
}

// IdleConn - async stand-in for deadlineconn.DeadlineConn on accepted connections: a read (write) that
// makes no progress for the configured idle timeout fails with TimedOut; progress re-arms the timer, except
// in strict read mode where the deadline stays absolute until the mode is changed.
pub struct IdleConn {
    inner: Conn,
    state: Arc<IdleState>,
    readSleep: Option<std::pin::Pin<Box<tokio::time::Sleep>>>,
    writeSleep: Option<std::pin::Pin<Box<tokio::time::Sleep>>>,
}

impl IdleConn {
    pub fn new(inner: Conn, readDeadline: Duration, writeDeadline: Duration) -> IdleConn {
        use std::sync::atomic::{AtomicBool, AtomicU64};
        IdleConn {
            inner,
            state: Arc::new(IdleState {
                readDeadlineStrict: AtomicBool::new(false),
                resetRead: AtomicBool::new(false),
                strictReadNs: AtomicU64::new(readDeadline.as_nanos() as u64),
                readNs: AtomicU64::new(readDeadline.as_nanos() as u64),
                writeNs: AtomicU64::new(writeDeadline.as_nanos() as u64),
            }),
            readSleep: None,
            writeSleep: None,
        }
    }

    pub fn Handle(&self) -> IdleHandle {
        IdleHandle(self.state.clone())
    }

    // SetReadDeadlineStrict controls whether idle renewal may extend an explicit deadline.
    pub fn SetReadDeadlineStrict(&self, strict: bool) {
        self.Handle().SetReadDeadlineStrict(strict)
    }
}

fn idle_timed_out(sleep: &mut Option<std::pin::Pin<Box<tokio::time::Sleep>>>, d: Duration, cx: &mut std::task::Context<'_>) -> bool {
    if d.is_zero() {
        return false;
    }
    let s = sleep.get_or_insert_with(|| Box::pin(tokio::time::sleep(d)));
    if std::future::Future::poll(s.as_mut(), cx).is_ready() {
        *sleep = None;
        return true;
    }
    false
}

impl tokio::io::AsyncRead for IdleConn {
    fn poll_read(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buf: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        use std::sync::atomic::Ordering::SeqCst;
        let this = self.get_mut();
        if this.state.resetRead.swap(false, SeqCst) {
            this.readSleep = None; // the mode changed: the old deadline no longer applies
        }
        let strict = this.state.readDeadlineStrict.load(SeqCst);
        match std::pin::Pin::new(&mut this.inner).poll_read(cx, buf) {
            std::task::Poll::Ready(r) => {
                if !strict || r.is_err() {
                    this.readSleep = None;
                }
                std::task::Poll::Ready(r)
            }
            std::task::Poll::Pending => {
                let d = Duration::from_nanos(if strict { this.state.strictReadNs.load(SeqCst) } else { this.state.readNs.load(SeqCst) });
                if idle_timed_out(&mut this.readSleep, d, cx) {
                    return std::task::Poll::Ready(Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "i/o timeout")));
                }
                std::task::Poll::Pending
            }
        }
    }
}

impl tokio::io::AsyncWrite for IdleConn {
    fn poll_write(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buf: &[u8]) -> std::task::Poll<std::io::Result<usize>> {
        let this = self.get_mut();
        match std::pin::Pin::new(&mut this.inner).poll_write(cx, buf) {
            std::task::Poll::Ready(r) => {
                this.writeSleep = None;
                std::task::Poll::Ready(r)
            }
            std::task::Poll::Pending => {
                let d = Duration::from_nanos(this.state.writeNs.load(std::sync::atomic::Ordering::SeqCst));
                if idle_timed_out(&mut this.writeSleep, d, cx) {
                    return std::task::Poll::Ready(Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "i/o timeout")));
                }
                std::task::Poll::Pending
            }
        }
    }
    fn poll_flush(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.get_mut().inner).poll_flush(cx)
    }
    fn poll_shutdown(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.get_mut().inner).poll_shutdown(cx)
    }
}

// AcceptedConn - an accepted connection with what net.Conn would answer: RemoteAddr / LocalAddr and the
// deadline handle that ConnState callbacks adjust.
pub struct AcceptedConn {
    pub conn: Conn,
    pub remote: Option<std::net::SocketAddr>,
    pub local: Option<std::net::SocketAddr>,
    pub idle: IdleHandle,
}

pub struct acceptResult {
    pub conn: Option<Conn>,
    pub remote: Option<std::net::SocketAddr>,
    pub local: Option<std::net::SocketAddr>,
    pub err: Option<Error>,
    pub lidx: usize,
}

// httpListener - HTTP listener capable of handling multiple server addresses.
pub struct httpListener {
    pub opts: TCPOptions,
    pub listeners: parking_lot::Mutex<Vec<Arc<tokio::net::TcpListener>>>, // underlying TCP listeners (released by Close).
    pub addrs: Vec<std::net::SocketAddr>, // local addresses of `listeners`, kept for Addr/Addrs after Close.
    pub acceptCh_tx: mpsc::Sender<acceptResult>,       // channel where all TCP listeners write accepted connection.
    pub acceptCh: tokio::sync::Mutex<mpsc::Receiver<acceptResult>>,
    pub ctxDoneCh: CancellationToken,
    pub ctxCanceler: CancellationToken,
}

impl httpListener {
    // start - starts separate goroutine for each TCP listener.  A valid new connection is passed to httpListener.acceptCh.
    pub fn start(&self) {
        // Closure to handle listener until httpListener.ctxDoneCh channel is closed.
        let handleListener = |idx: usize, ln: Arc<tokio::net::TcpListener>, acceptCh: mpsc::Sender<acceptResult>, ctxDoneCh: CancellationToken| async move {
            loop {
                // conn, err := ln.Accept()
                // NOTE: Go unblocks Accept() by closing the listener; here we also select on ctx done.
                let r = tokio::select! {
                    r = ln.accept() => r,
                    _ = ctxDoneCh.cancelled() => return,
                };
                let result = match r {
                    Ok((s, remote)) => {
                        // Go's listener accepts with TCP_NODELAY and 15s keep-alives (net.ListenConfig default).
                        let _ = s.set_nodelay(true);
                        let ka = Duration::from_secs(15);
                        let _ = socket2::SockRef::from(&s).set_tcp_keepalive(&socket2::TcpKeepalive::new().with_time(ka).with_interval(ka));
                        let local = s.local_addr().ok();
                        acceptResult { conn: Some(Box::new(s) as Conn), remote: Some(remote), local, err: None, lidx: idx }
                    }
                    Err(e) => acceptResult { conn: None, remote: None, local: None, err: Some(e.into()), lidx: idx },
                };
                tokio::select! {
                    _ = acceptCh.send(result) => {}
                    _ = ctxDoneCh.cancelled() => return,
                }
            }
        };

        // Start separate goroutine for each listener to handle connection.
        let listeners: Vec<Arc<tokio::net::TcpListener>> = self.listeners.lock().clone();
        for (idx, ln) in listeners.into_iter().enumerate() {
            tokio::spawn(handleListener(idx, ln, self.acceptCh_tx.clone(), self.ctxDoneCh.clone()));
        }
    }

    // Accept - reads from httpListener.acceptCh for one of previously accepted TCP connection and returns the same.
    pub async fn Accept(&self) -> Result<Conn> {
        Ok(self.AcceptConn().await?.conn)
    }

    // AcceptConn - Accept plus the connection's addresses and its deadline handle (net.Conn.RemoteAddr/LocalAddr and
    // the *DeadlineConn the server's ConnState callback receives).
    pub async fn AcceptConn(&self) -> Result<AcceptedConn> {
        let mut rx = self.acceptCh.lock().await;
        tokio::select! {
            result = rx.recv() => {
                let result = match result {
                    Some(r) => r,
                    None => return Err(anyhow!("invalid argument")),
                };
                if let Some(e) = result.err {
                    return Err(e);
                }
                let conn = IdleConn::new(result.conn.unwrap(), self.opts.IdleTimeout, self.opts.IdleTimeout);
                // Server.Init switches to rolling reads only after HTTP/1 headers are read.
                conn.SetReadDeadlineStrict(true);
                let idle = conn.Handle();
                return Ok(AcceptedConn { conn: Box::new(conn) as Conn, remote: result.remote, local: result.local, idle });
            }
            _ = self.ctxDoneCh.cancelled() => {}
        }
        Err(anyhow!("invalid argument")) // syscall.EINVAL
    }

    // Close - closes underneath all TCP listeners.
    pub fn Close(&self) -> Result<()> {
        self.ctxCanceler.cancel();

        // for i := range listener.listeners { listener.listeners[i].Close() }
        // tokio TcpListener has no explicit Close: the accept tasks exit on ctx cancel and drop their Arc, and the
        // Arcs held here go now, so the sockets are really closed and new connections are refused.
        self.listeners.lock().clear();

        Ok(())
    }

    // Addr - net.Listener interface compatible method returns net.Addr.  In case of multiple TCP listeners, it returns '0.0.0.0' as IP address.
    pub fn Addr(&self) -> std::net::SocketAddr {
        let addr = self.addrs[0];
        if self.addrs.len() == 1 {
            return addr;
        }

        // if tcpAddr, ok := addr.(*net.TCPAddr); ok {
        std::net::SocketAddr::new(std::net::IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED), addr.port())
        // panic("unknown address type on listener")
    }

    // Addrs - returns all address information of TCP listeners.
    pub fn Addrs(&self) -> Vec<std::net::SocketAddr> {
        self.addrs.clone()
    }
}

// TCPOptions specify customizable TCP optimizations on raw socket
#[derive(Clone, Default)]
pub struct TCPOptions {
    pub UserTimeout: i32, // this value is expected to be in milliseconds

    // When the net.Conn is a remote drive this value is honored, we close the connection to remote peer proactively.
    pub DriveOPTimeout: Option<Arc<dyn Fn() -> Duration + Send + Sync>>,

    pub SendBufSize: i32,  // SO_SNDBUF size for the socket connection, NOTE: this sets server and client connection
    pub RecvBufSize: i32,  // SO_RECVBUF size for the socket connection, NOTE: this sets server and client connection
    pub NoDelay: bool,     // Indicates callers to enable TCP_NODELAY on the net.Conn
    pub Interface: String, // This is a VRF device passed via `--interface` flag
    pub Trace: Option<Arc<dyn Fn(&str) + Send + Sync>>, // Trace when starting.
    pub IdleTimeout: Duration, // Incoming TCP read/write timeout
}

impl TCPOptions {
    // ForWebsocket returns TCPOptions valid for websocket net.Conn
    pub fn ForWebsocket(&self) -> TCPOptions {
        TCPOptions {
            UserTimeout: self.UserTimeout,
            Interface: self.Interface.clone(),
            SendBufSize: self.SendBufSize,
            RecvBufSize: self.RecvBufSize,
            NoDelay: true,
            ..Default::default()
        }
    }
}

// newHTTPListener - creates new httpListener object which is interface compatible to net.Listener.
// httpListener is capable to
// * listen to multiple addresses
// * controls incoming connections only doing HTTP protocol
pub async fn newHTTPListener(ctx: CancellationToken, serverAddrs: &[String], mut opts: TCPOptions) -> (Option<Arc<httpListener>>, Vec<Option<Error>>) {
    let mut listeners: Vec<Arc<tokio::net::TcpListener>> = Vec::with_capacity(serverAddrs.len());
    let mut listenErrs: Vec<Option<Error>> = (0..serverAddrs.len()).map(|_| None).collect();

    if opts.Trace.is_none() {
        opts.Trace = Some(Arc::new(|msg: &str| {})); // Noop if not defined.
    }
    let Trace = opts.Trace.clone().unwrap();

    // Unix listener with special TCP options.
    let listenCfg_Control = setTCPParametersFn(opts.clone());

    for (i, serverAddr) in serverAddrs.iter().enumerate() {
        let l = match net_ListenConfig_Listen(Some(&listenCfg_Control), "tcp", serverAddr).await {
            Ok(l) => l,
            Err(e) => {
                Trace(&("listenCfg.Listen: ".to_string() + &e.to_string()));

                listenErrs[i] = Some(e);
                continue;
            }
        };
        Trace(&("adding listener to ".to_string() + &l.local_addr().unwrap().to_string()));

        listeners.push(Arc::new(l));
    }

    if listeners.len() == 0 {
        // No listeners initialized, no need to continue
        return (None, listenErrs);
    }
    listeners.shrink_to_fit(); // slices.Clip(listeners)

    let ctx = ctx.child_token(); // ctx, cancel := context.WithCancel(ctx)
    let (tx, rx) = mpsc::channel(listeners.len());
    let n = listeners.len();
    let addrs: Vec<std::net::SocketAddr> = listeners.iter().map(|l| l.local_addr().unwrap()).collect();
    let listener = Arc::new(httpListener {
        listeners: parking_lot::Mutex::new(listeners),
        addrs,
        acceptCh_tx: tx,
        acceptCh: tokio::sync::Mutex::new(rx),
        opts: opts.clone(),
        ctxDoneCh: ctx.clone(),
        ctxCanceler: ctx,
    });
    Trace(&format!("opening {} listeners", n));
    listener.start();

    (Some(listener), listenErrs)
}
