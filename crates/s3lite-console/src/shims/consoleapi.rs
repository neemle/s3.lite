//! vendor shim `consoleapi` (owner: G4) -- stand-in for console/api.
//! The embedded s3.lite Console web UI/API has no Rust counterpart: typed globals/config + a Server
//! that starts the Rust console adapter (`crate::console`): Angular static files, `/api/v1` REST and
//! the object-manager websocket. `console_api` and `console::api` re-export this module.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use crate::console::server_port::ServerApi;
use crate::console::{server as console_server, static_files, ConsoleApp, ConsoleBackend, IamBackend};
use crate::env::{ConsoleEnv, DetachedEnv};
use crate::internal::http::serverTls;
use tokio_util::sync::CancellationToken;

pub use super::console_operations::LoggerFn;

// Console resource-limit environment variables preserved by resetConsoleEnvironment.
pub const ConsoleWSMaxConnections: &str = "CONSOLE_WS_MAX_CONNECTIONS";
pub const ConsoleWSMaxConnectionsPerClient: &str = "CONSOLE_WS_MAX_CONNECTIONS_PER_CLIENT";
pub const ConsoleWSMaxAnonymousConnections: &str = "CONSOLE_WS_MAX_ANONYMOUS_CONNECTIONS";
pub const ConsoleWSMaxAnonymousConnectionsPerClient: &str = "CONSOLE_WS_MAX_ANONYMOUS_CONNECTIONS_PER_CLIENT";

/// SwaggerJSON embedded version of the swagger document used at generation time.
// TODO(port): embed the console swagger documents
pub static SwaggerJSON: &[u8] = b"";

/// FlatSwaggerJSON embedded flattened version of the swagger document used at generation time.
pub static FlatSwaggerJSON: &[u8] = b"";

fn checkPositiveIntEnv(name: &str) -> Result<()> {
    if let Ok(v) = std::env::var(name) {
        if v.is_empty() {
            return Ok(());
        }
        match v.trim().parse::<i64>() {
            Ok(n) if n > 0 => {}
            _ => return Err(anyhow!("invalid value for {}: {:?}", name, v)),
        }
    }
    Ok(())
}

/// ConfigureEmbeddedSourceIPTrust validates the source-IP trust settings of the embedded console.
pub fn ConfigureEmbeddedSourceIPTrust() -> Result<()> {
    // TODO(port): console source-IP trust configuration (embedded mode trusts the server's own handling)
    Ok(())
}

/// ConfigureWebSocketLimits validates the websocket resource limits of the embedded console.
pub fn ConfigureWebSocketLimits() -> Result<()> {
    checkPositiveIntEnv(ConsoleWSMaxConnections)?;
    checkPositiveIntEnv(ConsoleWSMaxConnectionsPerClient)?;
    checkPositiveIntEnv(ConsoleWSMaxAnonymousConnections)?;
    checkPositiveIntEnv(ConsoleWSMaxAnonymousConnectionsPerClient)?;
    Ok(())
}

/// Server for the console (swagger-generated go-openapi server).
pub struct Server {
    pub EnabledListeners: Vec<String>,
    pub CleanupTimeout: Duration,
    pub GracefulTimeout: Duration,
    pub MaxHeaderSize: i64,
    pub SocketPath: String,
    pub Host: String,
    pub Port: i32,
    pub ListenLimit: i32,
    pub KeepAlive: Duration,
    pub ReadTimeout: Duration,
    pub WriteTimeout: Duration,
    pub TLSHost: String,
    pub TLSPort: i32,
    pub TLSCertificate: String,
    pub TLSCertificateKey: String,
    pub TLSCACertificate: String,
    pub TLSListenLimit: i32,
    pub TLSKeepAlive: Duration,
    pub TLSReadTimeout: Duration,
    pub TLSWriteTimeout: Duration,
    api: Option<super::console_operations::ConsoleAPI>,
    configured: bool,
    backend: Option<Arc<dyn ConsoleBackend>>,
    iam: Option<Arc<dyn IamBackend>>,
    server_api: Option<Arc<dyn ServerApi>>,
    env: Arc<dyn ConsoleEnv>,
    tls_certs: Option<Arc<s3lite_http::pkg::certs::Manager>>,
    app: Option<Arc<ConsoleApp>>,
    stop: CancellationToken,
}

/// NewServer creates a new api console server but does not configure it.
pub fn NewServer(api: super::console_operations::ConsoleAPI) -> Server {
    Server {
        EnabledListeners: Vec::new(),
        CleanupTimeout: Duration::from_secs(10),
        GracefulTimeout: Duration::from_secs(15),
        MaxHeaderSize: 1000000,
        SocketPath: "/var/run/console.sock".to_string(),
        Host: String::new(),
        Port: 0,
        ListenLimit: 0,
        KeepAlive: Duration::from_secs(3 * 60),
        ReadTimeout: Duration::from_secs(30),
        WriteTimeout: Duration::from_secs(60),
        TLSHost: String::new(),
        TLSPort: 0,
        TLSCertificate: String::new(),
        TLSCertificateKey: String::new(),
        TLSCACertificate: String::new(),
        TLSListenLimit: 0,
        TLSKeepAlive: Duration::from_secs(3 * 60),
        TLSReadTimeout: Duration::from_secs(30),
        TLSWriteTimeout: Duration::from_secs(60),
        api: Some(api),
        configured: false,
        backend: None, iam: None, server_api: None,
        env: Arc::new(DetachedEnv), tls_certs: None,
        app: None,
        stop: CancellationToken::new(),
    }
}

impl Server {
    /// UseBackend injects the port the console drives (set by the composition root before ConfigureAPI).
    pub fn UseBackend(&mut self, backend: Arc<dyn ConsoleBackend>) {
        self.backend = Some(backend);
    }

    /// UseIam injects the IAM port the console drives (set by the composition root before ConfigureAPI).
    pub fn UseIam(&mut self, iam: Arc<dyn IamBackend>) {
        self.iam = Some(iam);
    }

    /// UseServerApi injects the server API port (set by the composition root before ConfigureAPI).
    pub fn UseServerApi(&mut self, server: Arc<dyn ServerApi>) {
        self.server_api = Some(server);
    }

    /// UseEnv injects what the console reads from the running server (the TLS settings of the S3 listener); without
    /// it the server is detached and the https listener refuses to start.
    pub fn UseEnv(&mut self, env: Arc<dyn ConsoleEnv>) {
        self.env = env;
    }

    /// UseTlsCerts injects the server's TLS certificates manager (the certificate source of the https listener).
    pub fn UseTlsCerts(&mut self, certs: Option<Arc<s3lite_http::pkg::certs::Manager>>) {
        self.tls_certs = certs;
    }

    /// ConfigureAPI configures the API and handlers.
    pub fn ConfigureAPI(&mut self) {
        if let (Some(b), Some(iam)) = (&self.backend, &self.iam) {
            let mut app = ConsoleApp::new(b.clone(), iam.clone(), static_files::resolve_console_dir()).with_env(self.env.clone());
            if let Some(s) = &self.server_api {
                app = app.with_server(s.clone());
            }
            self.app = Some(Arc::new(app));
        }
        self.configured = true;
    }

    fn listen_addr(&self) -> String {
        let host = if self.Host.is_empty() { "0.0.0.0" } else { self.Host.as_str() };
        if host.contains(':') && !host.starts_with('[') {
            return format!("[{}]:{}", host, self.Port);
        }
        format!("{}:{}", host, self.Port)
    }

    /// tls_config builds the TLS server configuration of the https listener: the S3 listener's settings (min TLS 1.2,
    /// cipher policy, client identity) with the certificates of the server's certs.Manager (SNI + local address).
    fn tls_config(&self) -> Result<Arc<serverTls>> {
        let mgr = self.tls_certs.clone().ok_or_else(|| anyhow!("console: TLS is enabled but no certificate manager is available"))?;
        let mut cfg = self.env.tls_config(mgr.GetCertificate()).ok_or_else(|| anyhow!("console: TLS configuration is not available"))?;
        // the console listener speaks HTTP/1.1 only
        cfg.alpn_protocols = vec!["http/1.1".to_string()];
        Ok(Arc::new(serverTls::new(&cfg)?))
    }

    /// Serve binds the console address and serves in the background (returns once listening).
    /// With the "https" listener enabled (`--certs-dir`) the console is served over TLS only, never plain HTTP.
    pub fn Serve(&self) -> Result<()> {
        let app = self.app.clone().ok_or_else(|| anyhow!("console server is not configured"))?;
        let tls = if self.EnabledListeners.iter().any(|l| l == "https") { Some(self.tls_config()?) } else { None };
        let addr = self.listen_addr();
        let listener = console_server::bind(&addr).map_err(|e| anyhow!("unable to listen on console address {}: {}", addr, e))?;
        console_server::start_tls(listener, app, self.stop.clone(), tls)?;
        Ok(())
    }

    /// Shutdown server and clean up resources.
    pub fn Shutdown(&self) -> Result<()> {
        self.stop.cancel();
        Ok(())
    }
}
