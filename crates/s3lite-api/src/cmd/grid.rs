//! PORT OF go-src/cmd/grid.go (105 lines)
#![warn(unused_must_use)]
use crate::cmd::bootstrap_peer_server::ServerSystemConfig;
use crate::cmd::storage_rest_server::validate_storage_request_token;
use s3lite_kernel::domain::kernel::hostaddr::GLOBAL_DNS_CACHE;
use s3lite_ports::ports::iam::IamConfigWatcher;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_services::cmd::{
    AppState, HostPorts, IamStoreSlots, LifecycleSysHandle, ServerOptions, TierLookup, TlsMaterial,
    host, new_cached_auth_token, rt,
};
use s3lite_types::cmd::EndpointsListExt;
use s3lite_types::cmd::endpoint::EndpointServerPools;
use s3lite_types::prelude::Result;
use s3lite_types::reloc::iam::IamStorageWatcher;
use s3lite_xl_storage::host::XlStorageHost;
use std::sync::Arc;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_hash::internal::hash::reader::part_02_impl_reader::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;
use crate::internal::grid;
use crate::internal::http as xhttp;
use crate::internal::rest;
use s3lite_ctx::Ctx;
use futures::future::BoxFuture;





// &tls.Config{RootCAs: globalRootCAs, CipherSuites: crypto.TLSCiphers()}
pub(crate) fn grid_tls_config(rt: HostPorts<'static>) -> Option<Arc<rustls::ClientConfig>> {
    // TODO(port): CipherSuites: crypto::TLSCiphers() has no direct rustls equivalent here
    let mut roots = rustls::RootCertStore::empty();
    if let Some(cas) = rt.tls.root_cas().clone() {
        for der in cas.iter() {
            let _ = roots.add(rustls::pki_types::CertificateDer::from(der.clone()));
        }
    }
    Some(Arc::new(crate::internal::http::roots_client_config(roots)))
}

// xhttp::Conn (Send only) as a grid NetConn (needs Sync): serialise access through a mutex.
struct GridSyncConn(std::sync::Mutex<xhttp::Conn>);

impl tokio::io::AsyncRead for GridSyncConn {
    fn poll_read(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buffer: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        let mut guard = self.get_mut().0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        tokio::io::AsyncRead::poll_read(std::pin::Pin::new(&mut **guard), cx, buffer)
    }
}

impl tokio::io::AsyncWrite for GridSyncConn {
    fn poll_write(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buffer: &[u8]) -> std::task::Poll<std::io::Result<usize>> {
        let mut guard = self.get_mut().0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        tokio::io::AsyncWrite::poll_write(std::pin::Pin::new(&mut **guard), cx, buffer)
    }
    fn poll_flush(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        let mut guard = self.get_mut().0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        tokio::io::AsyncWrite::poll_flush(std::pin::Pin::new(&mut **guard), cx)
    }
    fn poll_shutdown(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        let mut guard = self.get_mut().0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        tokio::io::AsyncWrite::poll_shutdown(std::pin::Pin::new(&mut **guard), cx)
    }
}

// globalDNSCache.lookup_host as an xhttp::LookupHost
fn grid_lookup_host() -> xhttp::LookupHost {
    let resolver = GLOBAL_DNS_CACHE.clone();
    Arc::new(move |_ctx: tokio_util::sync::CancellationToken, host: String| {
        let resolver = resolver.clone();
        Box::pin(async move { resolver.lookup_host(&host).await }) as BoxFuture<'static, Result<Vec<String>>>
    })
}

// grid.ContextDialer(xhttp.DialContextWithLookupHost(lookupHost, xhttp.NewInternodeDialContext(..)))
pub(crate) fn grid_context_dialer(rt: HostPorts<'static>) -> grid::ContextDialer {
    let dc = xhttp::dial_context_with_lookup_host(
        Some(grid_lookup_host()),
        Some(xhttp::new_internode_dial_context(rest::DEFAULT_TIMEOUT, rt.options.tcp_options().for_websocket())),
    );
    grid::ContextDialer(Arc::new(move |ctx: Ctx, network: String, address: String| {
        let dc = dc.clone();
        Box::pin(async move {
            let connection = dc(ctx.to_token().clone(), network, address).await?;
            let nc: grid::NetConn = Box::new(GridSyncConn(std::sync::Mutex::new(connection)));
            Ok(nc)
        }) as BoxFuture<'static, Result<grid::NetConn>>
    }))
}

// A channel-closed style gate: the receiver turns true once `start` is cancelled.
pub(crate) fn grid_block_connect(start: &tokio_util::sync::CancellationToken) -> tokio::sync::watch::Receiver<bool> {
    let (sender, receiver) = tokio::sync::watch::channel(start.is_cancelled());
    let start = start.clone();
    tokio::spawn(async move {
        start.cancelled().await;
        let _ = sender.send(true);
    });
    receiver
}

pub async fn init_global_grid(app: &'static AppState, ctx: &Ctx, eps: &EndpointServerPools) -> Result<()> {
    let ctx: Ctx = ctx.clone();
    let (hosts, local) = eps.grid_hosts();
    let auth_fn: grid::AuthFn = Arc::from(new_cached_auth_token(&app.iam));
    let manager = grid::new_manager(ctx, grid::ManagerOptions {
        // Pass Dialer for websocket grid, make sure we do not
        // provide any DriveOPTimeout() function, as that is not
        // useful over persistent connections.
        dialer: Some(grid::connect_ws(
            Some(grid_context_dialer(app.host_ports())),
            auth_fn.clone(),
            // TODO(port): &tls.Config{RootCAs: globalRootCAs, CipherSuites: crypto.TLSCiphers()}
            grid_tls_config(app.host_ports()))),
        local: local,
        hosts: hosts,
        auth_token: Some(Arc::new(move |token: &str| validate_storage_request_token(&app.iam, token))),
        auth_fn: Some(auth_fn),
        block_connect: Some(grid_block_connect(&app.infra.grid_start)),
        // Record incoming and outgoing bytes.
        incoming: Some(Arc::new(move |n: i64| app.tele.conn_stats.inc_internode_input_bytes(n))),
        outgoing: Some(Arc::new(move |n: i64| app.tele.conn_stats.inc_internode_output_bytes(n))),
        trace_to: Some(Arc::clone(&app.tele.trace)),
        route_path: grid::ROUTE_PATH.to_string(),
        single_request_timeout: None,
    })?;
    app.infra.grid.store(Some(manager));
    Ok(())
}

pub async fn init_global_lock_grid(app: &'static AppState, ctx: &Ctx, eps: &EndpointServerPools) -> Result<()> {
    let ctx: Ctx = ctx.clone();
    let (hosts, local) = eps.grid_hosts();
    let auth_fn: grid::AuthFn = Arc::from(new_cached_auth_token(&app.iam));
    let manager = grid::new_manager(ctx, grid::ManagerOptions {
        // Pass Dialer for websocket grid, make sure we do not
        // provide any DriveOPTimeout() function, as that is not
        // useful over persistent connections.
        dialer: Some(grid::connect_ws_with_route_path(
            Some(grid_context_dialer(app.host_ports())),
            auth_fn.clone(),
            grid_tls_config(app.host_ports()),
            grid::ROUTE_LOCK_PATH)),
        local: local,
        hosts: hosts,
        auth_token: Some(Arc::new(move |token: &str| validate_storage_request_token(&app.iam, token))),
        auth_fn: Some(auth_fn),
        block_connect: Some(grid_block_connect(&app.infra.lock_grid_start)),
        // Record incoming and outgoing bytes.
        incoming: Some(Arc::new(move |n: i64| app.tele.conn_stats.inc_internode_input_bytes(n))),
        outgoing: Some(Arc::new(move |n: i64| app.tele.conn_stats.inc_internode_output_bytes(n))),
        trace_to: Some(Arc::clone(&app.tele.trace)),
        route_path: grid::ROUTE_LOCK_PATH.to_string(),
        single_request_timeout: None,
    })?;
    app.infra.lock_grid.store(Some(manager));
    Ok(())
}

// Grid payload codecs of the types that still live in the root crate. The transport (s3lite-grid) owns the
// `RoundTripper` trait and the registration macros but must not name these business types, so the services that own
// them register them here (the orphan rule allows it: the types are local). The payload types of the lower crates
// (types, rpc-proto, dsync) are registered by the grid crate itself. When a stem below moves into its own crate the
// line moves with it.
crate::impl_round_tripper_msgp!(
    ServerSystemConfig,
);

// realtimeMetrics is not ported to a Go-compatible msgp codec yet: rmp-serde named maps (fine between Rust nodes;
// the admin `metrics` stream and getMetricsRPC carry it as JSON, see tests/golden_peer_vectors.rs).

