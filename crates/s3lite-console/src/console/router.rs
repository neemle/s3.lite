//! Console request routing: static Angular app, `/api/v1` REST (web/swagger.yml) and `/ws/objectManager`.
use super::backend::{BackendError, ConsoleBackend};
use super::http::{self, Req, Resp};
use super::iam_port::{IamBackend, Identity};
use super::server_port::{ServerApi, UnavailableServer};
use super::login_limiter::{LoginGate, SourceLimiter};
use super::sessions::{SessionStore, SESSION_TTL};
use super::{auth_api, authz, bucket_api, iam_router, object_api, object_ops_api, ops_router, static_files, ws};
use futures::FutureExt;
use hyper::header::HeaderMap;
use hyper::Method;
use crate::env::{ConsoleEnv, DetachedEnv};
use std::collections::HashMap;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::Arc;

/// API_BASE is the swagger basePath.
pub const API_BASE: &str = "/api/v1";

/// Call is one parsed `/api/v1` request.
pub struct Call {
    pub method: Method,
    pub segs: Vec<String>,
    pub query: HashMap<String, String>,
    pub headers: HeaderMap,
    pub body: Option<hyper::body::Incoming>,
    /// peer is the address of the connection the request came in on (None when unknown).
    pub peer: Option<IpAddr>,
}

/// PeerAddr is the request extension the connection handler stamps on every request it serves.
#[derive(Debug, Clone, Copy)]
pub struct PeerAddr(pub IpAddr);

impl Call {
    fn from_request(req: Req) -> Call {
        let (parts, body) = req.into_parts();
        let peer = parts.extensions.get::<PeerAddr>().map(|p| p.0);
        Call {
            peer,
            segs: http::path_segments(parts.uri.path(), API_BASE),
            query: http::parse_query(parts.uri.query()),
            method: parts.method,
            headers: parts.headers,
            body: Some(body),
        }
    }

    /// read_body collects the request body (at most `limit` bytes).
    pub async fn read_body(&mut self, limit: usize) -> Result<bytes::Bytes, BackendError> {
        match self.body.take() {
            Some(b) => http::read_limited(b, limit).await,
            None => Ok(bytes::Bytes::new()),
        }
    }

    /// json_body reads and parses a JSON request body (at most `limit` bytes).
    pub async fn json_body(&mut self, limit: usize) -> Result<serde_json::Value, BackendError> {
        let raw = self.read_body(limit).await?;
        serde_json::from_slice(&raw).map_err(|_| BackendError::bad_request("invalid request body"))
    }

    pub fn q(&self, name: &str) -> String {
        self.query.get(name).cloned().unwrap_or_default()
    }
}

/// ConsoleApp is the console HTTP application (the inbound adapter).
pub struct ConsoleApp {
    pub backend: Arc<dyn ConsoleBackend>,
    pub iam: Arc<dyn IamBackend>,
    pub sessions: SessionStore,
    pub static_dir: PathBuf,
    /// server is the port to the server's own admin and S3 APIs (see `server_port`).
    pub server: Arc<dyn ServerApi>,
    /// env is what the console reads from the server above it (here: the trusted-proxy allow-list of the login throttle).
    pub env: Arc<dyn ConsoleEnv>,
    /// login_gate throttles `POST /login` per source address.
    pub login_gate: Arc<dyn LoginGate>,
}

impl ConsoleApp {
    pub fn new(backend: Arc<dyn ConsoleBackend>, iam: Arc<dyn IamBackend>, static_dir: PathBuf) -> ConsoleApp {
        let server: Arc<dyn ServerApi> = Arc::new(UnavailableServer);
        ConsoleApp {
            backend,
            iam,
            sessions: SessionStore::new(SESSION_TTL),
            static_dir,
            server,
            env: Arc::new(DetachedEnv),
            login_gate: Arc::new(SourceLimiter::standard()),
        }
    }

    /// with_env injects the server environment (trusted proxies of the login throttle).
    pub fn with_env(mut self, env: Arc<dyn ConsoleEnv>) -> ConsoleApp {
        self.env = env;
        self
    }

    /// with_login_gate replaces the login throttle (tests drive it with a fake clock).
    pub fn with_login_gate(mut self, gate: Arc<dyn LoginGate>) -> ConsoleApp {
        self.login_gate = gate;
        self
    }

    /// with_server injects the server API port.
    pub fn with_server(mut self, server: Arc<dyn ServerApi>) -> ConsoleApp {
        self.server = server;
        self
    }

    /// dispatch routes a request; a panicking handler turns into a 500 instead of killing the connection task.
    pub async fn dispatch(self: Arc<Self>, req: Req) -> Resp {
        let fut = self.clone().route(req);
        match std::panic::AssertUnwindSafe(fut).catch_unwind().await {
            Ok(resp) => resp,
            Err(_) => http::api_error(&BackendError::internal("internal error")),
        }
    }

    async fn route(self: Arc<Self>, req: Req) -> Resp {
        let path = req.uri().path().to_string();
        if path == "/ws/objectManager" {
            return ws::upgrade(self, req).await;
        }
        if path == API_BASE || path.starts_with("/api/v1/") {
            return self.api(Call::from_request(req)).await;
        }
        if req.method() == Method::GET || req.method() == Method::HEAD {
            return static_files::serve(&self.static_dir, &path).await;
        }
        http::text(405, "method not allowed")
    }

    /// authorize resolves the session of a request (the logged-in identity).
    pub fn authorize(&self, headers: &HeaderMap) -> Result<Identity, BackendError> {
        let token = http::session_token(headers).ok_or_else(|| BackendError::unauthorized("no session"))?;
        self.sessions.identity(&token).ok_or_else(|| BackendError::unauthorized("invalid or expired session"))
    }

    async fn api(&self, mut call: Call) -> Resp {
        let segs = call.segs.clone();
        let s: Vec<&str> = segs.iter().map(String::as_str).collect();
        match (call.method.as_str(), s.as_slice()) {
            ("GET", ["login"]) => return auth_api::login_detail(),
            ("POST", ["login"]) => return auth_api::login(self, &mut call).await,
            ("POST", ["login", "oauth2", "auth"]) => return auth_api::oauth2_auth(),
            ("GET", ["download-shared-object", token]) => return object_ops_api::shared_download(self, token).await,
            _ => {}
        }
        if let super::route_table::Lookup::NoPath | super::route_table::Lookup::WrongMethod(_) =
            super::route_table::lookup(call.method.as_str(), &s)
        {
            return super::go_api::unmatched(call.method.as_str(), &s);
        }
        let who = match self.authorize(&call.headers) {
            Ok(u) => u,
            Err(e) => return http::api_error(&e),
        };
        self.protected(&mut call, &s, &who).await
    }

    async fn protected(&self, call: &mut Call, s: &[&str], who: &Identity) -> Resp {
        match (call.method.as_str(), s) {
            ("POST", ["logout"]) => auth_api::logout(self, call),
            ("GET", ["session"]) => auth_api::session(self, who).await,
            _ => match iam_router::route(self, call, s, who).await {
                Some(resp) => resp,
                None => match ops_router::route(self, call, s, who).await {
                    Some(resp) => resp,
                    None => self.buckets_and_objects(call, s, who).await,
                },
            },
        }
    }

    async fn buckets_and_objects(&self, call: &mut Call, s: &[&str], who: &Identity) -> Resp {
        if let Err(e) = authz::guard_bucket_route(self, who, call, s).await {
            return http::api_error(&e);
        }
        match (call.method.as_str(), s) {
            ("GET", ["buckets"]) => bucket_api::list(self, who).await,
            ("POST", ["buckets"]) => bucket_api::make(self, who, call).await,
            ("DELETE", ["buckets", name]) => bucket_api::delete(self, name).await,
            (_, ["buckets", name, "objects", ..]) => self.objects(call, name, s).await,
            _ => self.bucket_settings(call, s, who).await,
        }
    }

    async fn bucket_settings(&self, call: &mut Call, s: &[&str], who: &Identity) -> Resp {
        match (call.method.as_str(), s) {
            ("GET", ["buckets", name, "versioning"]) => bucket_api::versioning(self, name).await,
            ("GET", ["buckets", name, "object-locking"]) => bucket_api::object_locking(self, name).await,
            ("GET", ["buckets", name, "quota"]) => bucket_api::quota(self, name).await,
            ("POST", ["buckets", name, "delete-objects"]) => object_api::delete_many(self, who, name, call).await,
            _ => super::go_api::unmatched(call.method.as_str(), s),
        }
    }

    async fn objects(&self, call: &mut Call, bucket: &str, s: &[&str]) -> Resp {
        let tail = if s.len() > 3 { s[3] } else { "" };
        match (call.method.as_str(), tail) {
            ("GET", "") if s.len() == 3 => object_api::list(self, bucket, call).await,
            ("DELETE", "") if s.len() == 3 => object_api::delete(self, bucket, call).await,
            ("POST", "upload") => object_api::upload(self, bucket, call).await,
            ("GET", "download") => object_api::download(self, bucket, call).await,
            ("GET", "metadata") => object_api::metadata(self, bucket, call).await,
            _ => super::go_api::unmatched(call.method.as_str(), s),
        }
    }
}
