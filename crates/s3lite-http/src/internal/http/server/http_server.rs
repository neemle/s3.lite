use crate::internal::http::server::ConnState::*;
use crate::internal::http::dial_dnscache::Conn;
use crate::internal::http::front::{FrontBody, FrontService};
use crate::internal::http::listener::{AcceptedConn, HttpListener, IdleHandle, TCPOptions, new_http_listener};
use crate::internal::http::tlsconf::{ServerTls, connection_state};
use crate::internal::http::tlsverify::accept_tls;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use std::time::Duration;
use futures::future::BoxFuture;
use futures::FutureExt;
use std::sync::atomic::{AtomicI32, AtomicU32, Ordering};
use tokio_util::sync::CancellationToken;
use crate::internal::handlers::SourceTrust;
use s3lite_ctx::Ctx;
use s3lite_tlskit::{ClientHelloInfo, ServerTlsConfig, TlsConnInfo};
use crate::internal::http::server::fallback::{
    Fallback, FallbackCall, box_fallback, expectation, expectation_failed, not_found_fallback,
    serve_fallback,
};
use crate::internal::http::server::surface::{
    ClaimFn, ConnMeta, Surface, SurfaceCall, SurfaceGate, admit_front, enter_gate, serve_surface,
    shutdown_reply, surface_for,
};
use crate::internal::http::server::upgrade::{UpgradeSlot, UpgradedConn, UpgradedIo, UpgradedIoAdapter};
use crate::internal::http::server::server_serve::serve_conn;
use crate::internal::http::server::conn_state_fn::ConnStateFn;
use crate::internal::http::server::serve_cfg::ServeCfg;

// HttpServer - stand-in for the embedded net/http.Server
#[derive(Clone, Default)]
pub struct HttpServer {
    // the service that answers what no surface claims when there is no front service (see `UseFallback`)
    pub fallback: Option<Fallback>,
    pub tls_config: Option<ServerTlsConfig>,
    pub conn_state: Option<ConnStateFn>,
    pub idle_timeout: Duration,
    pub read_timeout: Duration,
    pub read_header_timeout: Duration,
    pub write_timeout: Duration,
    pub max_header_bytes: usize,
    pub base_context: Option<Arc<dyn Fn() -> CancellationToken + Send + Sync>>,
    pub error_log: Option<Arc<dyn Fn(&str) + Send + Sync>>, // *log.Logger
    // axum routers served before the fallback (see surface.rs)
    pub surfaces: Vec<Surface>,
    pub surface_gate: Option<SurfaceGate>,
    pub front: Option<Arc<dyn FrontService>>,              // answers every request no surface claimed (the S3 listener)
    pub source_trust: Arc<SourceTrust>,                    // which peers may tell the server where a request came from
}

impl HttpServer {
// Serve accepts incoming connections on the Listener l.
    pub(crate) async fn serve(&self, listener: Arc<HttpListener>, tls_config: Option<ServerTlsConfig>) -> Result<()> {
        let Some(fallback) = self.fallback.clone() else {
            return Err(anyhow!("http: nil Handler"));
        };
        let config = Arc::new(ServeCfg {
            fallback,
            tls: tls_config.as_ref().map(ServerTls::new).transpose()?,
            conn_state: self.conn_state.clone(),
            idle_timeout: self.idle_timeout,
            read_timeout: self.read_timeout,
            read_header_timeout: if self.read_header_timeout.is_zero() { self.read_timeout } else { self.read_header_timeout },
            write_timeout: self.write_timeout,
            max_header_bytes: self.max_header_bytes,
            base_ctx: match &self.base_context {
                Some(f) => Ctx::from(f()),
                None => Ctx::background(),
            },
            error_log: self.error_log.clone(),
            surfaces: self.surfaces.clone(),
            gate: self.surface_gate.clone(),
            front: self.front.clone(),
            source_trust: self.source_trust.clone(),
        });
        loop {
            let accepted = listener.accept_conn().await?;
            tokio::spawn(serve_conn(config.clone(), accepted));
        }
    }
}
