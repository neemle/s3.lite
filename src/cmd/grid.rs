//! PORT OF go-src/cmd/grid.go (105 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use once_cell::sync::Lazy;
use crate::internal::crypto;
use crate::internal::grid;
use crate::internal::http as xhttp;
use crate::internal::rest;
use s3lite_ctx::Ctx;
use futures::future::BoxFuture;

// globalGrid is the global grid manager.
pub static globalGrid: arc_swap::ArcSwapOption<grid::Manager> = arc_swap::ArcSwapOption::const_empty();

// globalLockGrid is the global lock grid manager.
pub static globalLockGrid: arc_swap::ArcSwapOption<grid::Manager> = arc_swap::ArcSwapOption::const_empty();

// globalGridStart is a channel that will block startup of grid connections until closed.
pub static globalGridStart: Lazy<tokio_util::sync::CancellationToken> = Lazy::new(|| tokio_util::sync::CancellationToken::new()); // make(chan struct{})

// globalLockGridStart is a channel that will block startup of lock grid connections until closed.
pub static globalLockGridStart: Lazy<tokio_util::sync::CancellationToken> = Lazy::new(|| tokio_util::sync::CancellationToken::new()); // make(chan struct{})

// &tls.Config{RootCAs: globalRootCAs, CipherSuites: crypto.TLSCiphers()}
fn gridTLSConfig() -> Option<Arc<rustls::ClientConfig>> {
    // TODO(port): CipherSuites: crypto::TLSCiphers() has no direct rustls equivalent here
    let mut roots = rustls::RootCertStore::empty();
    if let Some(cas) = globalRootCAs.read().clone() {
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
        let mut g = self.get_mut().0.lock().unwrap_or_else(|e| e.into_inner());
        tokio::io::AsyncRead::poll_read(std::pin::Pin::new(&mut **g), cx, buf)
    }
}

impl tokio::io::AsyncWrite for gridSyncConn {
    fn poll_write(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buf: &[u8]) -> std::task::Poll<std::io::Result<usize>> {
        let mut g = self.get_mut().0.lock().unwrap_or_else(|e| e.into_inner());
        tokio::io::AsyncWrite::poll_write(std::pin::Pin::new(&mut **g), cx, buf)
    }
    fn poll_flush(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        let mut g = self.get_mut().0.lock().unwrap_or_else(|e| e.into_inner());
        tokio::io::AsyncWrite::poll_flush(std::pin::Pin::new(&mut **g), cx)
    }
    fn poll_shutdown(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        let mut g = self.get_mut().0.lock().unwrap_or_else(|e| e.into_inner());
        tokio::io::AsyncWrite::poll_shutdown(std::pin::Pin::new(&mut **g), cx)
    }
}

// globalDNSCache.LookupHost as an xhttp::LookupHost
fn gridLookupHost() -> xhttp::LookupHost {
    let resolver = globalDNSCache.clone();
    Arc::new(move |ctx: tokio_util::sync::CancellationToken, host: String| {
        let resolver = resolver.clone();
        Box::pin(async move { resolver.LookupHost(ctx, &host).await }) as BoxFuture<'static, Result<Vec<String>>>
    })
}

// grid.ContextDialer(xhttp.DialContextWithLookupHost(lookupHost, xhttp.NewInternodeDialContext(..)))
fn gridContextDialer() -> grid::ContextDialer {
    let dc = xhttp::DialContextWithLookupHost(
        Some(gridLookupHost()),
        Some(xhttp::NewInternodeDialContext(rest::DefaultTimeout, globalTCPOptions.read().ForWebsocket())),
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

pub async fn initGlobalGrid(ctx: &Ctx, eps: &EndpointServerPools) -> Result<()> {
    let ctx: Ctx = ctx.clone();
    let (hosts, local) = eps.GridHosts();
    let authFn: grid::AuthFn = Arc::from(newCachedAuthToken());
    let g = grid::NewManager(ctx, grid::ManagerOptions {
        // Pass Dialer for websocket grid, make sure we do not
        // provide any DriveOPTimeout() function, as that is not
        // useful over persistent connections.
        Dialer: Some(grid::ConnectWS(
            Some(gridContextDialer()),
            authFn.clone(),
            // TODO(port): &tls.Config{RootCAs: globalRootCAs, CipherSuites: crypto.TLSCiphers()}
            gridTLSConfig())),
        Local: local,
        Hosts: hosts,
        AuthToken: Some(Arc::new(validateStorageRequestToken)),
        AuthFn: Some(authFn),
        BlockConnect: Some(gridBlockConnect(&globalGridStart)),
        // Record incoming and outgoing bytes.
        Incoming: Some(Arc::new(|n: i64| globalConnStats.incInternodeInputBytes(n))),
        Outgoing: Some(Arc::new(|n: i64| globalConnStats.incInternodeOutputBytes(n))),
        TraceTo: Some(Arc::clone(&globalTrace)),
        RoutePath: grid::RoutePath.to_string(),
    })?;
    globalGrid.store(Some(g));
    return Ok(());
}

pub async fn initGlobalLockGrid(ctx: &Ctx, eps: &EndpointServerPools) -> Result<()> {
    let ctx: Ctx = ctx.clone();
    let (hosts, local) = eps.GridHosts();
    let authFn: grid::AuthFn = Arc::from(newCachedAuthToken());
    let g = grid::NewManager(ctx, grid::ManagerOptions {
        // Pass Dialer for websocket grid, make sure we do not
        // provide any DriveOPTimeout() function, as that is not
        // useful over persistent connections.
        Dialer: Some(grid::ConnectWSWithRoutePath(
            Some(gridContextDialer()),
            authFn.clone(),
            gridTLSConfig(),
            grid::RouteLockPath)),
        Local: local,
        Hosts: hosts,
        AuthToken: Some(Arc::new(validateStorageRequestToken)),
        AuthFn: Some(authFn),
        BlockConnect: Some(gridBlockConnect(&globalLockGridStart)),
        // Record incoming and outgoing bytes.
        Incoming: Some(Arc::new(|n: i64| globalConnStats.incInternodeInputBytes(n))),
        Outgoing: Some(Arc::new(|n: i64| globalConnStats.incInternodeOutputBytes(n))),
        TraceTo: Some(Arc::clone(&globalTrace)),
        RoutePath: grid::RouteLockPath.to_string(),
    })?;
    globalLockGrid.store(Some(g));
    return Ok(());
}

// Grid payload codecs of the types that still live in the root crate. The transport (s3lite-grid) owns the
// `RoundTripper` trait and the registration macros but must not name these business types, so the services that own
// them register them here (the orphan rule allows it: the types are local). The payload types of the lower crates
// (types, rpc-proto, dsync) are registered by the grid crate itself. When a stem below moves into its own crate the
// line moves with it.
crate::impl_RoundTripper_msgp!(
    lockRequesterInfo,
    ServerSystemConfig,
    MetricV2,
    SRMetricsSummary,
    DailyAllTierStats,
    listPathOptions,
);

// realtimeMetrics is not ported to a Go-compatible msgp codec yet: rmp-serde named maps (fine between Rust nodes;
// the admin `metrics` stream and getMetricsRPC carry it as JSON, see tests/golden_peer_vectors.rs).
crate::impl_RoundTripper_serde!(realtimeMetrics);
