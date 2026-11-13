//! Console HTTP/1.1 listener (hyper): accept loop, one task per connection, no panics escape.
use super::router::ConsoleApp;
use hyper_util::rt::{TokioIo, TokioTimer};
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
    let listener = TcpListener::from_std(listener)?;
    tokio::spawn(accept_loop(listener, app, stop));
    Ok(())
}

async fn accept_loop(listener: TcpListener, app: Arc<ConsoleApp>, stop: CancellationToken) {
    loop {
        tokio::select! {
            _ = stop.cancelled() => return,
            accepted = listener.accept() => match accepted {
                Ok((stream, _)) => {
                    tokio::spawn(serve_connection(stream, app.clone(), stop.clone()));
                }
                Err(_) => tokio::time::sleep(ACCEPT_ERROR_BACKOFF).await,
            },
        }
    }
}

async fn serve_connection(stream: TcpStream, app: Arc<ConsoleApp>, stop: CancellationToken) {
    let svc = hyper::service::service_fn(move |req| {
        let app = app.clone();
        async move { Ok::<_, std::convert::Infallible>(app.dispatch(req).await) }
    });
    let conn = hyper::server::conn::http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(HEADER_READ_TIMEOUT)
        .serve_connection(TokioIo::new(stream), svc)
        .with_upgrades();
    tokio::pin!(conn);
    tokio::select! {
        _ = &mut conn => {}
        _ = stop.cancelled() => conn.as_mut().graceful_shutdown(),
    }
}
