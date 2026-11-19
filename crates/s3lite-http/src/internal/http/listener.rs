//! PORT OF go-src/internal/http/listener.go (194 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;


// ---- stand-ins for Go's syscall.RawConn / net.ListenConfig ----

// RawConn - stand-in for syscall.RawConn: the raw socket descriptor (the fd).
pub(crate) type RawConn = i64;

// ControlFn - stand-in for net.ListenConfig.Control / net.Dialer.Control
// func(network, address string, c syscall.RawConn) error
pub(crate) type ControlFn = Arc<dyn Fn(&str, &str, RawConn) -> Result<()> + Send + Sync>;

pub(crate) fn raw_conn_of(socket: &tokio::net::TcpSocket) -> RawConn {
    use std::os::fd::AsRawFd;
    socket.as_raw_fd() as i64
}

// net_ListenConfig_Listen - stand-in for (&net.ListenConfig{Control: control}).Listen(ctx, "tcp", address)
/// A TCP socket of the family of `address` (nothing is bound or connected yet).
pub(crate) fn new_socket(address: std::net::SocketAddr) -> std::io::Result<tokio::net::TcpSocket> {
    let socket = socket2::Socket::new(socket2::Domain::for_address(address), socket2::Type::STREAM, Some(socket2::Protocol::TCP))?;
    socket.set_nonblocking(true)?;
    Ok(tokio::net::TcpSocket::from_std_stream(socket.into()))
}

pub(crate) async fn net_listen_config_listen(control: &ControlFn, network: &str, address: &str) -> Result<tokio::net::TcpListener> {
    // Go's net.Listen treats an empty host (":9000") as the wildcard address (dual-stack when IPv6 is
    // available); the system resolver rejects an empty host, so spell the wildcards out.
    let addrs: Vec<std::net::SocketAddr> = match address.strip_prefix(':').map(str::parse::<u16>) {
        Some(Ok(port)) => vec![
            std::net::SocketAddr::from((std::net::Ipv6Addr::UNSPECIFIED, port)),
            std::net::SocketAddr::from((std::net::Ipv4Addr::UNSPECIFIED, port)),
        ],
        _ => tokio::net::lookup_host(address.to_string()).await?.collect(),
    };
    let mut last: Option<Error> = None;
    for addr in addrs {
        let bound: Result<tokio::net::TcpListener> = (|| {
            let sock = new_socket(addr)?;
            sock.set_reuseaddr(true)?;
            let _ = control(network, address, raw_conn_of(&sock));
            sock.bind(addr)?;
            Ok(sock.listen(1024)?)
        })();
        match bound {
            Ok(listener) => return Ok(listener),
            Err(error) => last = Some(error),
        }
    }
    Err(last.unwrap_or_else(|| anyhow!("listen {} {}: no suitable address found", network, address)))
}

// IdleState - the deadline settings of one accepted connection, shared between the connection itself (which is
// owned by the HTTP server once accepted) and the IdleHandle the ConnState callbacks keep.
pub(crate) struct IdleState {
    read_deadline_strict: std::sync::atomic::AtomicBool,
    reset_read: std::sync::atomic::AtomicBool,
    strict_read_ns: std::sync::atomic::AtomicU64, // absolute read limit while waiting for a request (StateNew / StateIdle)
    read_ns: std::sync::atomic::AtomicU64,       // rolling read limit while a request is being served (StateActive)
    write_ns: std::sync::atomic::AtomicU64,      // rolling write limit
}

// IdleHandle - what net/http hands to ConnState callbacks as net.Conn (the *deadlineconn.DeadlineConn in Go).
#[derive(Clone)]
pub struct IdleHandle(Arc<IdleState>);

impl IdleHandle {
    // SetReadDeadlineStrict controls whether idle renewal may extend an explicit deadline: strict = one absolute
    // deadline for the next read to make progress (armed from now), otherwise every read that makes progress
    // re-arms the idle limit.
    pub fn set_read_deadline_strict(&self, strict: bool) {
        self.0.read_deadline_strict.store(strict, std::sync::atomic::Ordering::SeqCst);
        self.0.reset_read.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    // ClearTimeouts removes every deadline of the connection (it was taken over by another protocol).
    pub fn clear_timeouts(&self) {
        use std::sync::atomic::Ordering::SeqCst;
        self.0.strict_read_ns.store(0, SeqCst);
        self.0.read_ns.store(0, SeqCst);
        self.0.write_ns.store(0, SeqCst);
        self.0.read_deadline_strict.store(false, SeqCst);
        self.0.reset_read.store(true, SeqCst);
    }

    // SetTimeouts - http.Server IdleTimeout / ReadTimeout / WriteTimeout (zero keeps the listener's setting).
    pub fn set_timeouts(&self, idle: Duration, read: Duration, write: Duration) {
        use std::sync::atomic::Ordering::SeqCst;
        if !idle.is_zero() {
            self.0.strict_read_ns.store(idle.as_nanos() as u64, SeqCst);
        }
        if !read.is_zero() {
            self.0.read_ns.store(read.as_nanos() as u64, SeqCst);
        }
        if !write.is_zero() {
            self.0.write_ns.store(write.as_nanos() as u64, SeqCst);
        }
    }
}

// IdleConn - async stand-in for deadlineconn.DeadlineConn on accepted connections: a read (write) that
// makes no progress for the configured idle timeout fails with TimedOut; progress re-arms the timer, except
// in strict read mode where the deadline stays absolute until the mode is changed.
pub struct IdleConn {
    inner: Conn,
    state: Arc<IdleState>,
    read_sleep: Option<std::pin::Pin<Box<tokio::time::Sleep>>>,
    write_sleep: Option<std::pin::Pin<Box<tokio::time::Sleep>>>,
}

impl IdleConn {
    pub fn new(inner: Conn, read_deadline: Duration, write_deadline: Duration) -> IdleConn {
        use std::sync::atomic::{AtomicBool, AtomicU64};
        IdleConn {
            inner,
            state: Arc::new(IdleState {
                read_deadline_strict: AtomicBool::new(false),
                reset_read: AtomicBool::new(false),
                strict_read_ns: AtomicU64::new(read_deadline.as_nanos() as u64),
                read_ns: AtomicU64::new(read_deadline.as_nanos() as u64),
                write_ns: AtomicU64::new(write_deadline.as_nanos() as u64),
            }),
            read_sleep: None,
            write_sleep: None,
        }
    }

    pub fn handle(&self) -> IdleHandle {
        IdleHandle(self.state.clone())
    }

    // SetReadDeadlineStrict controls whether idle renewal may extend an explicit deadline.
    pub fn set_read_deadline_strict(&self, strict: bool) {
        self.handle().set_read_deadline_strict(strict)
    }
}

fn idle_timed_out(sleep: &mut Option<std::pin::Pin<Box<tokio::time::Sleep>>>, timeout: Duration, cx: &mut std::task::Context<'_>) -> bool {
    if timeout.is_zero() {
        return false;
    }
    let sleep_timer = sleep.get_or_insert_with(|| Box::pin(tokio::time::sleep(timeout)));
    if std::future::Future::poll(sleep_timer.as_mut(), cx).is_ready() {
        *sleep = None;
        return true;
    }
    false
}

impl tokio::io::AsyncRead for IdleConn {
    fn poll_read(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buffer: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        use std::sync::atomic::Ordering::SeqCst;
        let this = self.get_mut();
        if this.state.reset_read.swap(false, SeqCst) {
            this.read_sleep = None; // the mode changed: the old deadline no longer applies
        }
        let strict = this.state.read_deadline_strict.load(SeqCst);
        match std::pin::Pin::new(&mut this.inner).poll_read(cx, buffer) {
            std::task::Poll::Ready(result) => {
                if !strict || result.is_err() {
                    this.read_sleep = None;
                }
                std::task::Poll::Ready(result)
            }
            std::task::Poll::Pending => {
                let timeout = Duration::from_nanos(if strict { this.state.strict_read_ns.load(SeqCst) } else { this.state.read_ns.load(SeqCst) });
                if idle_timed_out(&mut this.read_sleep, timeout, cx) {
                    return std::task::Poll::Ready(Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "i/o timeout")));
                }
                std::task::Poll::Pending
            }
        }
    }
}

impl tokio::io::AsyncWrite for IdleConn {
    fn poll_write(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buffer: &[u8]) -> std::task::Poll<std::io::Result<usize>> {
        let this = self.get_mut();
        match std::pin::Pin::new(&mut this.inner).poll_write(cx, buffer) {
            std::task::Poll::Ready(result) => {
                this.write_sleep = None;
                std::task::Poll::Ready(result)
            }
            std::task::Poll::Pending => {
                let timeout = Duration::from_nanos(this.state.write_ns.load(std::sync::atomic::Ordering::SeqCst));
                if idle_timed_out(&mut this.write_sleep, timeout, cx) {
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

pub(crate) struct AcceptResult {
    pub conn: Option<Conn>,
    pub remote: Option<std::net::SocketAddr>,
    pub local: Option<std::net::SocketAddr>,
    pub err: Option<Error>,
}

// httpListener - HTTP listener capable of handling multiple server addresses.
pub struct HttpListener {
    pub opts: TCPOptions,
    pub listeners: parking_lot::Mutex<Vec<Arc<tokio::net::TcpListener>>>, // underlying TCP listeners (released by Close).
    pub addrs: Vec<std::net::SocketAddr>, // local addresses of `listeners`, kept for Addr/Addrs after Close.
    pub(crate) accept_ch_tx: mpsc::Sender<AcceptResult>,       // channel where all TCP listeners write accepted connection.
    pub(crate) accept_ch: tokio::sync::Mutex<mpsc::Receiver<AcceptResult>>,
    pub ctx_done_ch: CancellationToken,
    pub ctx_canceler: CancellationToken,
}

impl AcceptResult {
    /// The outcome of one `accept` of a TCP listener.
    fn of(accepted: std::io::Result<(tokio::net::TcpStream, std::net::SocketAddr)>) -> AcceptResult {
        match accepted {
            Ok((stream, remote)) => {
                // Go's listener accepts with TCP_NODELAY and 15s keep-alives (net.ListenConfig default).
                let _ = stream.set_nodelay(true);
                let period = Duration::from_secs(15);
                let _ = socket2::SockRef::from(&stream).set_tcp_keepalive(&socket2::TcpKeepalive::new().with_time(period).with_interval(period));
                let local = stream.local_addr().ok();
                AcceptResult { conn: Some(Box::new(stream) as Conn), remote: Some(remote), local, err: None }
            }
            Err(error) => AcceptResult { conn: None, remote: None, local: None, err: Some(error.into()) },
        }
    }
}

impl HttpListener {
    // start - starts separate goroutine for each TCP listener.  A valid new connection is passed to httpListener.acceptCh.
    pub fn start(&self) {
        // Start separate goroutine for each listener to handle connection.
        let listeners: Vec<Arc<tokio::net::TcpListener>> = self.listeners.lock().clone();
        for listener in listeners {
            tokio::spawn(Self::accept_loop(listener, self.accept_ch_tx.clone(), self.ctx_done_ch.clone()));
        }
    }

    // Handles one listener until httpListener.ctxDoneCh channel is closed.
    async fn accept_loop(listener: Arc<tokio::net::TcpListener>, accept_ch: mpsc::Sender<AcceptResult>, ctx_done_ch: CancellationToken) {
        loop {
            // conn, err := ln.Accept()
            // NOTE: Go unblocks Accept() by closing the listener; here we also select on ctx done.
            let accepted = tokio::select! {
                result = listener.accept() => result,
                _ = ctx_done_ch.cancelled() => return,
            };
            tokio::select! {
                _ = accept_ch.send(AcceptResult::of(accepted)) => {}
                _ = ctx_done_ch.cancelled() => return,
            }
        }
    }

    // Accept - reads from httpListener.acceptCh for one of previously accepted TCP connection and returns the same.
    // AcceptConn - Accept plus the connection's addresses and its deadline handle (net.Conn.RemoteAddr/LocalAddr and
    // the *DeadlineConn the server's ConnState callback receives).
    pub async fn accept_conn(&self) -> Result<AcceptedConn> {
        let mut receiver = self.accept_ch.lock().await;
        tokio::select! {
            result = receiver.recv() => {
                let result = match result {
                    Some(result) => result,
                    None => return Err(anyhow!("invalid argument")),
                };
                if let Some(error) = result.err {
                    return Err(error);
                }
                let connection = IdleConn::new(result.conn.unwrap(), self.opts.idle_timeout, self.opts.idle_timeout);
                // Server.Init switches to rolling reads only after HTTP/1 headers are read.
                connection.set_read_deadline_strict(true);
                let idle = connection.handle();
                return Ok(AcceptedConn { conn: Box::new(connection) as Conn, remote: result.remote, local: result.local, idle });
            }
            _ = self.ctx_done_ch.cancelled() => {}
        }
        Err(anyhow!("invalid argument")) // syscall.EINVAL
    }

    // Close - closes underneath all TCP listeners.
    pub fn close(&self) -> Result<()> {
        self.ctx_canceler.cancel();

        // for i := range listener.listeners { listener.listeners[i].Close() }
        // tokio TcpListener has no explicit Close: the accept tasks exit on ctx cancel and drop their Arc, and the
        // Arcs held here go now, so the sockets are really closed and new connections are refused.
        self.listeners.lock().clear();

        Ok(())
    }

    // Addr - net.Listener interface compatible method returns net.Addr.  In case of multiple TCP listeners, it returns '0.0.0.0' as IP address.
    pub fn addr(&self) -> std::net::SocketAddr {
        let address = self.addrs[0];
        if self.addrs.len() == 1 {
            return address;
        }

        // if tcpAddr, ok := addr.(*net.TCPAddr); ok {
        std::net::SocketAddr::new(std::net::IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED), address.port())
        // panic("unknown address type on listener")
    }

    // Addrs - returns all address information of TCP listeners.
    pub fn addrs(&self) -> Vec<std::net::SocketAddr> {
        self.addrs.clone()
    }
}

// TCPOptions specify customizable TCP optimizations on raw socket
#[derive(Clone, Default)]
pub struct TCPOptions {
    pub user_timeout: i32, // this value is expected to be in milliseconds

    // When the net.Conn is a remote drive this value is honored, we close the connection to remote peer proactively.
    pub drive_op_timeout: Option<Arc<dyn Fn() -> Duration + Send + Sync>>,

    pub send_buf_size: i32,  // SO_SNDBUF size for the socket connection, NOTE: this sets server and client connection
    pub recv_buf_size: i32,  // SO_RECVBUF size for the socket connection, NOTE: this sets server and client connection
    pub no_delay: bool,     // Indicates callers to enable TCP_NODELAY on the net.Conn
    pub interface: String, // This is a VRF device passed via `--interface` flag
    pub trace: Option<Arc<dyn Fn(&str) + Send + Sync>>, // Trace when starting.
    pub idle_timeout: Duration, // Incoming TCP read/write timeout
}

impl TCPOptions {
    // ForWebsocket returns TCPOptions valid for websocket net.Conn
    pub fn for_websocket(&self) -> TCPOptions {
        TCPOptions {
            user_timeout: self.user_timeout,
            interface: self.interface.clone(),
            send_buf_size: self.send_buf_size,
            recv_buf_size: self.recv_buf_size,
            no_delay: true,
            ..Default::default()
        }
    }
}

// Binds every address with the special TCP options; the error of an address that could not be bound is kept at its position.
async fn bind_listeners(server_addrs: &[String], options: &TCPOptions, trace: &(dyn Fn(&str) + Send + Sync)) -> (Vec<Arc<tokio::net::TcpListener>>, Vec<Option<Error>>) {
    let mut listeners: Vec<Arc<tokio::net::TcpListener>> = Vec::with_capacity(server_addrs.len());
    let mut listen_errs: Vec<Option<Error>> = (0..server_addrs.len()).map(|_| None).collect();

    // Unix listener with special TCP options.
    let listen_cfg_control = set_tcp_parameters_fn(options.clone());

    for (i, server_addr) in server_addrs.iter().enumerate() {
        let listener = match net_listen_config_listen(&listen_cfg_control, "tcp", server_addr).await {
            Ok(listener) => listener,
            Err(error) => {
                trace(&("listenCfg.Listen: ".to_string() + &error.to_string()));

                listen_errs[i] = Some(error);
                continue;
            }
        };
        trace(&("adding listener to ".to_string() + &listener.local_addr().unwrap().to_string()));

        listeners.push(Arc::new(listener));
    }
    (listeners, listen_errs)
}

// newHTTPListener - creates new httpListener object which is interface compatible to net.Listener.
// httpListener is capable to
// * listen to multiple addresses
// * controls incoming connections only doing HTTP protocol
pub async fn new_http_listener(ctx: CancellationToken, server_addrs: &[String], mut options: TCPOptions) -> (Option<Arc<HttpListener>>, Vec<Option<Error>>) {
    if options.trace.is_none() {
        options.trace = Some(Arc::new(|_msg: &str| {})); // Noop if not defined.
    }
    let trace = options.trace.clone().unwrap();

    let (mut listeners, listen_errs) = bind_listeners(server_addrs, &options, trace.as_ref()).await;

    if listeners.len() == 0 {
        // No listeners initialized, no need to continue
        return (None, listen_errs);
    }
    listeners.shrink_to_fit(); // slices.Clip(listeners)

    let ctx = ctx.child_token(); // ctx, cancel := context.WithCancel(ctx)
    let (sender, receiver) = mpsc::channel(listeners.len());
    let n = listeners.len();
    let addrs: Vec<std::net::SocketAddr> = listeners.iter().map(|listener| listener.local_addr().unwrap()).collect();
    let listener = Arc::new(HttpListener {
        listeners: parking_lot::Mutex::new(listeners),
        addrs,
        accept_ch_tx: sender,
        accept_ch: tokio::sync::Mutex::new(receiver),
        opts: options.clone(),
        ctx_done_ch: ctx.clone(),
        ctx_canceler: ctx,
    });
    trace(&format!("opening {} listeners", n));
    listener.start();

    (Some(listener), listen_errs)
}
