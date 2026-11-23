use crate::internal::http::dial_dnscache::Conn;
use crate::internal::http::dial_linux::set_tcp_parameters_fn;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use crate::internal::http::listener::raw_conn::RawConn;
use crate::internal::http::listener::control_fn::ControlFn;
use crate::internal::http::listener::http_listener::HttpListener;
use crate::internal::http::listener::tcp_options::TCPOptions;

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

pub(super) fn idle_timed_out(sleep: &mut Option<std::pin::Pin<Box<tokio::time::Sleep>>>, timeout: Duration, cx: &mut std::task::Context<'_>) -> bool {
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
