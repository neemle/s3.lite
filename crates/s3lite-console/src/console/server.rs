//! Console HTTP/1.1 listener (hyper): accept loop, one task per connection, no panics escape.
//! With a TLS configuration (`--certs-dir`, Go: EnabledListeners=["https"]) every connection is wrapped in the same
//! rustls server side as the S3 listener (`internal::http::serverTls`): certificates are picked per connection by
//! SNI / local address through certs.Manager, so a certificate reload applies to the console as well.
use super::router::{ConsoleApp, PeerAddr};
use crate::internal::http::serverTls;
use hyper_util::rt::{TokioIo, TokioTimer};
use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream};
use tokio_util::sync::CancellationToken;

const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(30);
const ACCEPT_ERROR_BACKOFF: Duration = Duration::from_millis(100);

/// bind opens the listening socket synchronously so that bind errors reach the caller.
pub fn bind(addr: &str) -> std::io::Result<std::net::TcpListener> {
    let l = std::net::TcpListener::bind(addr)?;
    l.set_nonblocking(true)?;
    Ok(l)
}

/// start runs the accept loop on the current tokio runtime until `stop` is cancelled.
pub fn start(listener: std::net::TcpListener, app: Arc<ConsoleApp>, stop: CancellationToken) -> std::io::Result<()> {
    start_tls(listener, app, stop, None)
}

/// start_tls is `start` with an optional TLS server configuration (None = plain HTTP).
pub fn start_tls(listener: std::net::TcpListener, app: Arc<ConsoleApp>, stop: CancellationToken, tls: Option<Arc<serverTls>>) -> std::io::Result<()> {
    let listener = TcpListener::from_std(listener)?;
    tokio::spawn(accept_loop(listener, app, stop, tls));
    Ok(())
}

async fn accept_loop(listener: TcpListener, app: Arc<ConsoleApp>, stop: CancellationToken, tls: Option<Arc<serverTls>>) {
    loop {
        tokio::select! {
            _ = stop.cancelled() => return,
            accepted = listener.accept() => match accepted {
                Ok((stream, peer)) => {
                    tokio::spawn(serve_connection(stream, peer.ip(), app.clone(), stop.clone(), tls.clone()));
                }
                Err(_) => tokio::time::sleep(ACCEPT_ERROR_BACKOFF).await,
            },
        }
    }
}

/// handshake runs the TLS handshake of one console connection (SNI + local address select the certificate).
async fn handshake(stream: TcpStream, tls: &serverTls) -> anyhow::Result<tokio_rustls::server::TlsStream<TcpStream>> {
    let local = stream.local_addr().ok();
    let start = tokio_rustls::LazyConfigAcceptor::new(rustls::server::Acceptor::default(), stream).await?;
    let sni = start.client_hello().server_name().unwrap_or("").to_string();
    let cfg = tls.configForHello(&sni, &local.map(|a| a.ip().to_string()).unwrap_or_default())?;
    let stream = start.into_stream(cfg).await?;
    Ok(stream)
}

async fn serve_connection(stream: TcpStream, peer: IpAddr, app: Arc<ConsoleApp>, stop: CancellationToken, tls: Option<Arc<serverTls>>) {
    match tls {
        None => serve_io(TokioIo::new(stream), peer, app, stop).await,
        Some(t) => {
            let hs = tokio::time::timeout(HEADER_READ_TIMEOUT, handshake(stream, &t));
            match hs.await {
                Ok(Ok(s)) => serve_io(TokioIo::new(s), peer, app, stop).await,
                _ => {} // failed or stalled handshake: drop the connection (Go logs nothing for the console either)
            }
        }
    }
}

async fn serve_io<I>(io: I, peer: IpAddr, app: Arc<ConsoleApp>, stop: CancellationToken)
where
    I: hyper::rt::Read + hyper::rt::Write + Unpin + Send + 'static,
{
    let svc = hyper::service::service_fn(move |mut req| {
        let app = app.clone();
        req.extensions_mut().insert(PeerAddr(peer));
        async move { Ok::<_, std::convert::Infallible>(app.dispatch(req).await) }
    });
    let conn = hyper::server::conn::http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(HEADER_READ_TIMEOUT)
        .serve_connection(io, svc)
        .with_upgrades();
    tokio::pin!(conn);
    tokio::select! {
        _ = &mut conn => {}
        _ = stop.cancelled() => conn.as_mut().graceful_shutdown(),
    }
}
