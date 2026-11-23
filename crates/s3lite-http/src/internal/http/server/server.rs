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
use crate::internal::http::server::server_serve::{http_err_server_closed, rearm_read_deadline};
use crate::internal::http::server::conn_state::ConnState;
use crate::internal::http::server::conn_state_fn::ConnStateFn;
use crate::internal::http::server::http_server::HttpServer;
use crate::internal::http::server::serve_fn::ServeFn;

// Server - extended http.Server supports multiple addresses to serve and enhanced connection handling.
pub struct Server {
    pub http_server: parking_lot::Mutex<HttpServer>,                     // embedded http.Server (Init replaces ConnState through &self)
    pub addrs: Vec<String>,                                              // addresses on which the server listens for new connection.
    pub tcp_options: TCPOptions,                                          // all the configurable TCP conn specific configurable options.
    pub listener_mutex: parking_lot::Mutex<()>,                           // to guard 'listener' field.
    pub listener: parking_lot::Mutex<Option<Arc<HttpListener>>>,         // HTTP listener for all 'Addrs' field.
    pub in_shutdown: Arc<AtomicU32>,                                      // indicates whether the server is in shutdown or not
    pub request_count: Arc<AtomicI32>,                                    // counter holds no. of request in progress.
}

impl Server {
// GetRequestCount - returns number of request in progress.
    pub fn get_request_count(&self) -> i32 {
        self.request_count.load(Ordering::SeqCst)
    }

// Init - init HTTP server
    pub async fn initialize(&self, listen_ctx: &Ctx, listen_err_callback: impl Fn(&str, &Error)) -> Result<ServeFn> {
        let listen_ctx: tokio_util::sync::CancellationToken = listen_ctx.to_token();
        // Take a copy of server fields.
        let (tls_config, conn_state): (Option<ServerTlsConfig>, Option<ConnStateFn>) = {
            let guard = self.http_server.lock();
            (guard.tls_config.clone(), guard.conn_state.clone())
        };

        // Create new HTTP listener.
        let (listener, listen_errs) = new_http_listener(listen_ctx, &self.addrs, self.tcp_options.clone()).await;
        self.report_listen_errors(&listen_errs, listen_err_callback)?;
        let listener = listener.unwrap();
        self.open_gate(&listener);

        self.http_server.lock().conn_state = Some(Arc::new(move |connection: &dyn std::any::Any, state: ConnState| {
            rearm_read_deadline(connection, state);
            if let Some(conn_state) = &conn_state {
                conn_state(connection, state);
            }
        }));

        // var l net.Listener = listener
        // if tlsConfig != nil { l = tls.NewListener(listener, tlsConfig) }
        // (TLS wrapping is performed inside HttpServer::Serve, TODO(port))

        let http_server = self.http_server.lock().clone();
        let serve: ServeFn = Box::new(move || async move { http_server.serve(listener, tls_config).await }.boxed());

        Ok(serve)
    }

// Reports every address that could not be bound; no address bound at all is an error.
    fn report_listen_errors(&self, listen_errs: &[Option<Error>], listen_err_callback: impl Fn(&str, &Error)) -> Result<()> {
        let mut interface_found = false;
        for (address, listen_error) in self.addrs.iter().zip(listen_errs) {
            match listen_error {
                Some(error) => listen_err_callback(address, error),
                None => interface_found = true,
            }
        }
        if interface_found { Ok(()) } else { Err(anyhow!("no available interface found")) }
    }

// The gate of the surfaces and the fallback: 503 (service unavailable) while the server is in shutdown, and the count
    // of the requests in flight; the listener is the one `shutdown` closes.
    fn open_gate(&self, listener: &Arc<HttpListener>) {
        let _guard = self.listener_mutex.lock();
        let mut http_server = self.http_server.lock();
        http_server.surface_gate = Some(SurfaceGate { in_shutdown: self.in_shutdown.clone(), request_count: self.request_count.clone() });
        *self.listener.lock() = Some(listener.clone());
    }

// Shutdown - shuts down HTTP server.
    pub fn shutdown(&self) -> Result<()> {
        let guard = self.listener_mutex.lock();
        if self.listener.lock().is_none() {
            drop(guard);
            return Err(http_err_server_closed());
        }
        drop(guard);

        if self.in_shutdown.fetch_add(1, Ordering::SeqCst) + 1 > 1 {
            // shutdown in progress
            return Err(http_err_server_closed());
        }

        // Close underneath HTTP listener.
        let guard = self.listener_mutex.lock();
        let error = self.listener.lock().as_ref().unwrap().close();
        drop(guard);
        error?;

        // Wait for opened connection to be closed up to Shutdown timeout.
        Ok(())
    }

// UseIdleTimeout configure idle connection timeout
    pub fn use_idle_timeout(&mut self, timeout: Duration) -> &mut Server {
        self.http_server.get_mut().idle_timeout = timeout;
        self
    }

// UseReadTimeout configure connection request read timeout.
    pub fn use_read_timeout(&mut self, timeout: Duration) -> &mut Server {
        self.http_server.get_mut().read_timeout = timeout;
        self
    }

// UseReadHeaderTimeout configure read header timeout
    pub fn use_read_header_timeout(&mut self, timeout: Duration) -> &mut Server {
        self.http_server.get_mut().read_header_timeout = timeout;
        self
    }

// UseWriteTimeout configure connection response write timeout.
    pub fn use_write_timeout(&mut self, timeout: Duration) -> &mut Server {
        self.http_server.get_mut().write_timeout = timeout;
        self
    }

// UseFallback configures the service that answers what no surface claims when no front service is installed (an `axum::Router` is one)
    pub fn use_fallback<S>(&mut self, service: S) -> &mut Server
    where
        S: tower::Service<hyper::Request<axum::body::Body>, Response = hyper::Response<axum::body::Body>, Error = std::convert::Infallible>
            + Clone
            + Send
            + Sync
            + 'static,
        S::Future: Send + 'static,
    {
        self.http_server.get_mut().fallback = Some(box_fallback(service));
        self
    }

// UseSurfaces configures the axum routers that serve their paths before the fallback
    pub fn use_surfaces(&mut self, surfaces: Vec<Surface>) -> &mut Server {
        self.http_server.get_mut().surfaces = surfaces;
        self
    }

// UseFrontService installs the service that answers every request no surface claims (the fallback is not asked then)
    pub fn use_front_service(&mut self, f: Arc<dyn FrontService>) -> &mut Server {
        self.http_server.get_mut().front = Some(f);
        self
    }

// UseSourceTrust sets which peers may tell the server where a request came from (X-Forwarded-For and the like)
    pub fn use_source_trust(&mut self, trust: Arc<SourceTrust>) -> &mut Server {
        self.http_server.get_mut().source_trust = trust;
        self
    }

// UseTLSConfig pass configured TLSConfig for this HTTP *Server
    pub fn use_tls_config(&mut self, config: Option<ServerTlsConfig>) -> &mut Server {
        self.http_server.get_mut().tls_config = config;
        self
    }

// UseBaseContext use custom base context for this HTTP *Server
    pub fn use_base_context(&mut self, ctx: &Ctx) -> &mut Server {
        let ctx: tokio_util::sync::CancellationToken = ctx.to_token();
        self.http_server.get_mut().base_context = Some(Arc::new(move || ctx.clone()));
        self
    }

// UseCustomLogger use customized logger for this HTTP *Server
    pub fn use_custom_logger(&mut self, logger: Arc<dyn Fn(&str) + Send + Sync>) -> &mut Server {
        self.http_server.get_mut().error_log = Some(logger);
        self
    }

// UseTCPOptions use custom TCP options on raw socket
    pub fn use_tcp_options(&mut self, options: TCPOptions) -> &mut Server {
        self.tcp_options = options;
        self
    }
}
