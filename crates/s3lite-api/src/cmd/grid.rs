//! PORT OF go-src/cmd/grid.go (105 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use std::sync::LazyLock;
use crate::internal::crypto;
use crate::internal::grid;
use crate::internal::http as xhttp;
use crate::internal::rest;
use s3lite_ctx::Ctx;
use futures::future::BoxFuture;





// &tls.Config{RootCAs: globalRootCAs, CipherSuites: crypto.TLSCiphers()}
fn gridTLSConfig(app: &'static AppState) -> Option<Arc<rustls::ClientConfig>> {
    // TODO(port): CipherSuites: crypto::TLSCiphers() has no direct rustls equivalent here
    let mut roots = rustls::RootCertStore::empty();
    if let Some(cas) = app.rt.root_c_as.read().clone() {
        for der in cas.iter() {
            let _ = roots.add(rustls::pki_types::CertificateDer::from(der.clone()));
        }
    }
    Some(Arc::new(crate::internal::http::RootsClientConfig(roots)))
}

// xhttp::Conn (Send only) as a grid NetConn (needs Sync): serialise access through a mutex.
struct gridSyncConn(std::sync::Mutex<xhttp::Conn>);

impl tokio::io::AsyncRead for gridSyncConn {
    fn poll_read(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buf: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        let mut g = self.get_mut().0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        tokio::io::AsyncRead::poll_read(std::pin::Pin::new(&mut **g), cx, buf)
    }
}

impl tokio::io::AsyncWrite for gridSyncConn {
    fn poll_write(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buf: &[u8]) -> std::task::Poll<std::io::Result<usize>> {
        let mut g = self.get_mut().0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        tokio::io::AsyncWrite::poll_write(std::pin::Pin::new(&mut **g), cx, buf)
    }
    fn poll_flush(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        let mut g = self.get_mut().0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        tokio::io::AsyncWrite::poll_flush(std::pin::Pin::new(&mut **g), cx)
    }
    fn poll_shutdown(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        let mut g = self.get_mut().0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        tokio::io::AsyncWrite::poll_shutdown(std::pin::Pin::new(&mut **g), cx)
    }
}

// globalDNSCache.lookup_host as an xhttp::LookupHost
fn gridLookupHost() -> xhttp::LookupHost {
    let resolver = globalDNSCache.clone();
    Arc::new(move |_ctx: tokio_util::sync::CancellationToken, host: String| {
        let resolver = resolver.clone();
        Box::pin(async move { resolver.lookup_host(&host).await }) as BoxFuture<'static, Result<Vec<String>>>
    })
}

// grid.ContextDialer(xhttp.DialContextWithLookupHost(lookupHost, xhttp.NewInternodeDialContext(..)))
fn gridContextDialer(app: &'static AppState) -> grid::ContextDialer {
    let dc = xhttp::DialContextWithLookupHost(
        Some(gridLookupHost()),
        Some(xhttp::NewInternodeDialContext(rest::DefaultTimeout, app.rt.tcp_options.read().ForWebsocket())),
    );
    grid::ContextDialer(Arc::new(move |ctx: Ctx, network: String, addr: String| {
        let dc = dc.clone();
        Box::pin(async move {
            let conn = dc(ctx.to_token().clone(), network, addr).await?;
            let nc: grid::NetConn = Box::new(gridSyncConn(std::sync::Mutex::new(conn)));
            Ok(nc)
        }) as BoxFuture<'static, Result<grid::NetConn>>
    }))
}

// A channel-closed style gate: the receiver turns true once `start` is cancelled.
fn gridBlockConnect(start: &tokio_util::sync::CancellationToken) -> tokio::sync::watch::Receiver<bool> {
    let (tx, rx) = tokio::sync::watch::channel(start.is_cancelled());
    let start = start.clone();
    tokio::spawn(async move {
        start.cancelled().await;
        let _ = tx.send(true);
    });
    rx
}

pub async fn initGlobalGrid(app: &'static AppState, ctx: &Ctx, eps: &EndpointServerPools) -> Result<()> {
    let ctx: Ctx = ctx.clone();
    let (hosts, local) = eps.GridHosts();
    let authFn: grid::AuthFn = Arc::from(newCachedAuthToken(&app.iam));
    let g = grid::NewManager(ctx, grid::ManagerOptions {
        // Pass Dialer for websocket grid, make sure we do not
        // provide any DriveOPTimeout() function, as that is not
        // useful over persistent connections.
        Dialer: Some(grid::ConnectWS(
            Some(gridContextDialer(app)),
            authFn.clone(),
            // TODO(port): &tls.Config{RootCAs: globalRootCAs, CipherSuites: crypto.TLSCiphers()}
            gridTLSConfig(app))),
        Local: local,
        Hosts: hosts,
        AuthToken: Some(Arc::new(move |token: &str| validateStorageRequestToken(&app.iam, token))),
        AuthFn: Some(authFn),
        BlockConnect: Some(gridBlockConnect(&app.infra.grid_start)),
        // Record incoming and outgoing bytes.
        Incoming: Some(Arc::new(move |n: i64| app.tele.conn_stats.incInternodeInputBytes(n))),
        Outgoing: Some(Arc::new(move |n: i64| app.tele.conn_stats.incInternodeOutputBytes(n))),
        TraceTo: Some(Arc::clone(&app.tele.trace)),
        RoutePath: grid::RoutePath.to_string(),
        SingleRequestTimeout: None,
    })?;
    app.infra.grid.store(Some(g));
    Ok(())
}

pub async fn initGlobalLockGrid(app: &'static AppState, ctx: &Ctx, eps: &EndpointServerPools) -> Result<()> {
    let ctx: Ctx = ctx.clone();
    let (hosts, local) = eps.GridHosts();
    let authFn: grid::AuthFn = Arc::from(newCachedAuthToken(&app.iam));
    let g = grid::NewManager(ctx, grid::ManagerOptions {
        // Pass Dialer for websocket grid, make sure we do not
        // provide any DriveOPTimeout() function, as that is not
        // useful over persistent connections.
        Dialer: Some(grid::ConnectWSWithRoutePath(
            Some(gridContextDialer(app)),
            authFn.clone(),
            gridTLSConfig(app),
            grid::RouteLockPath)),
        Local: local,
        Hosts: hosts,
        AuthToken: Some(Arc::new(move |token: &str| validateStorageRequestToken(&app.iam, token))),
        AuthFn: Some(authFn),
        BlockConnect: Some(gridBlockConnect(&app.infra.lock_grid_start)),
        // Record incoming and outgoing bytes.
        Incoming: Some(Arc::new(move |n: i64| app.tele.conn_stats.incInternodeInputBytes(n))),
        Outgoing: Some(Arc::new(move |n: i64| app.tele.conn_stats.incInternodeOutputBytes(n))),
        TraceTo: Some(Arc::clone(&app.tele.trace)),
        RoutePath: grid::RouteLockPath.to_string(),
        SingleRequestTimeout: None,
    })?;
    app.infra.lock_grid.store(Some(g));
    Ok(())
}

// Grid payload codecs of the types that still live in the root crate. The transport (s3lite-grid) owns the
// `RoundTripper` trait and the registration macros but must not name these business types, so the services that own
// them register them here (the orphan rule allows it: the types are local). The payload types of the lower crates
// (types, rpc-proto, dsync) are registered by the grid crate itself. When a stem below moves into its own crate the
// line moves with it.
crate::impl_RoundTripper_msgp!(
    ServerSystemConfig,
);

// realtimeMetrics is not ported to a Go-compatible msgp codec yet: rmp-serde named maps (fine between Rust nodes;
// the admin `metrics` stream and getMetricsRPC carry it as JSON, see tests/golden_peer_vectors.rs).

