//! Route tables for the surfaces whose handlers are still written against the net/http-style shim (admin, STS, KMS).
//!
//! A table keeps the registration order and the matching rules of the old mux routers (method, path template, query
//! patterns, matcher functions: the first route that matches wins) but is served by axum: one axum route per path, a
//! dispatcher that picks the entry, and the shim handler runs through `serve_shim`. Compression is a tower layer on the
//! paths that may be compressed. A handler that is ported to axum types gets its own axum route and leaves the table.
use super::trace::{TraceCfg, traced};
use super::RestReq;
use crate::internal::http::serve_shim;
use s3lite_types::reloc::api_errors::APIError;
use crate::vendor::net_http::HandlerFunc;
use axum::extract::{RawPathParams, Request, State};
use axum::response::{IntoResponse, Response};
use http::{HeaderMap, Method, Uri};
use regex::Regex;
use std::collections::HashMap;
use std::sync::Arc;
use tower_http::compression::predicate::{NotForContentType, Predicate, SizeAbove};
use tower_http::compression::{CompressionLayer, CompressionLevel};

/// What a matcher function sees of a request.
pub struct RouteReq<'a> {
    pub method: &'a Method,
    pub uri: &'a Uri,
    pub headers: &'a HeaderMap,
}

type Matcher = Arc<dyn Fn(&RouteReq) -> bool + Send + Sync>;

/// A handler written for axum types: the request view and the route variables in, the reply out.
pub type Native = Arc<dyn Fn(RestReq, HashMap<String, String>) -> futures::future::BoxFuture<'static, Response> + Send + Sync>;

/// A query pattern: `key` must be present with a value that matches; a `{name:re}` template captures the value as `name`.
struct QueryPattern {
    key: String,
    value: Regex,
    capture: Option<String>,
}

/// One route.
pub struct Entry {
    methods: Vec<Method>,
    path: String,
    queries: Vec<QueryPattern>,
    matchers: Vec<Matcher>,
    handler: Option<HandlerFunc>,
    native: Option<Native>,
    compress: bool,
}

/// A query value template of the old routers: a literal, or `{name:regex}`.
fn query_pattern(key: &str, template: &str) -> QueryPattern {
    let (capture, re) = match template.strip_prefix('{').and_then(|t| t.strip_suffix('}')) {
        Some(t) => match t.split_once(':') {
            Some((name, re)) => (Some(name.to_string()), re.to_string()),
            None => (Some(t.to_string()), ".*".to_string()),
        },
        None => (None, regex::escape(template)),
    };
    let value = Regex::new(&format!("^(?:{re})$")).expect("route query pattern");
    QueryPattern { key: key.to_string(), value, capture }
}

impl Entry {
    /// Adds query patterns, as `key, template` pairs.
    pub fn queries(&mut self, pairs: &[&str]) -> &mut Entry {
        self.queries.extend(pairs.chunks_exact(2).map(|kv| query_pattern(kv[0], kv[1])));
        self
    }

    /// Adds a condition on the request head.
    pub fn matcher(&mut self, f: impl Fn(&RouteReq) -> bool + Send + Sync + 'static) -> &mut Entry {
        self.matchers.push(Arc::new(f));
        self
    }

    pub fn handler(&mut self, h: HandlerFunc) -> &mut Entry {
        self.handler = Some(h);
        self
    }

    /// The handler of the route, written for axum types (see `rest_kit::native`).
    pub fn native(&mut self, h: Native) -> &mut Entry {
        self.native = Some(h);
        self
    }

    /// The reply of this route is streamed or already compressed: no compression layer.
    pub fn no_compress(&mut self) -> &mut Entry {
        self.compress = false;
        self
    }

    /// The variables the queries capture when all patterns match.
    fn match_queries(&self, query: &[(String, String)]) -> Option<HashMap<String, String>> {
        let mut vars = HashMap::new();
        for p in &self.queries {
            let value = query.iter().find(|(k, v)| *k == p.key && p.value.is_match(v)).map(|(_, v)| v)?;
            if let Some(name) = &p.capture {
                vars.insert(name.clone(), value.clone());
            }
        }
        Some(vars)
    }

    fn matches_head(&self, req: &RouteReq, query: &[(String, String)]) -> Option<HashMap<String, String>> {
        (self.methods.contains(req.method) && self.matchers.iter().all(|m| m(req))).then(|| self.match_queries(query)).flatten()
    }
}

/// The routes of one surface under a path prefix.
pub struct RouteTable {
    prefix: String,
    entries: Vec<Entry>,
    not_found: Option<HandlerFunc>,
    method_not_allowed: Option<HandlerFunc>,
    trace: Option<TraceCfg>,
}

fn decoded_query(uri: &Uri) -> Vec<(String, String)> {
    uri.query().map(|q| url::form_urlencoded::parse(q.as_bytes()).into_owned().collect()).unwrap_or_default()
}

impl RouteTable {
    pub fn new(prefix: &str) -> RouteTable {
        RouteTable { prefix: prefix.to_string(), entries: Vec::new(), not_found: None, method_not_allowed: None, trace: None }
    }

    /// A new route for the methods and the path (below the prefix; `{name}` is a path variable, `{name:.*}` the rest).
    pub fn route(&mut self, methods: &[Method], path: &str) -> &mut Entry {
        self.entries.push(Entry { methods: methods.to_vec(), path: path.to_string(), queries: Vec::new(), matchers: Vec::new(), handler: None, native: None, compress: true });
        self.entries.last_mut().expect("just pushed")
    }

    /// Traces (and counts) the calls of the native handlers; the shim handlers trace themselves.
    pub fn traced(&mut self, cfg: TraceCfg) {
        self.trace = Some(cfg);
    }

    /// The handler for a path no route serves.
    pub fn not_found(&mut self, h: HandlerFunc) {
        self.not_found = Some(h);
    }

    /// The handler for a path that is served for other methods.
    pub fn method_not_allowed(&mut self, h: HandlerFunc) {
        self.method_not_allowed = Some(h);
    }

    /// Wraps every handler (the middleware of the surface).
    pub fn wrap_all(&mut self, wrap: impl Fn(HandlerFunc) -> HandlerFunc) {
        for e in &mut self.entries {
            e.handler = e.handler.take().map(&wrap);
        }
        self.not_found = self.not_found.take().map(&wrap);
        self.method_not_allowed = self.method_not_allowed.take().map(&wrap);
    }

    /// What the table claims, for a surface that shares its path space with another (the routes have literal paths).
    pub fn claim(&self) -> Claim {
        Claim { entries: Arc::new(self.entries.iter().map(Entry::shared).collect()) }
    }

    /// The axum paths of a template (`{name:.*}` becomes `{*name}`, and the path without it too: it matches empty).
    fn axum_paths(&self, template: &str) -> Vec<String> {
        let full = format!("{}{}", self.prefix, template);
        match full.rsplit_once("/{").and_then(|(head, tail)| tail.strip_suffix(":.*}").map(|name| (head, name))) {
            Some((head, name)) => vec![format!("{head}/{{*{name}}}"), format!("{head}/")],
            None => vec![full],
        }
    }

    /// The axum router of the table, with the reply for a path no route has.
    pub fn into_router(self) -> axum::Router {
        let missing = self.missing_group();
        self.into_routes().fallback(move |req: Request| async move { dispatch_missing(&missing, req).await })
    }

    fn missing_group(&self) -> Arc<Group> {
        Arc::new(Group { entries: Vec::new(), not_found: self.not_found.clone(), method_not_allowed: self.method_not_allowed.clone(), trace: self.trace })
    }

    /// The axum router of the routes only (to be merged into a router that has the fallback).
    pub fn into_routes(self) -> axum::Router {
        let RouteTable { prefix: _, entries: _, not_found, method_not_allowed, trace } = &self;
        let trace = *trace;
        let (not_found, method_not_allowed) = (not_found.clone(), method_not_allowed.clone());
        let paths: Vec<Vec<String>> = self.entries.iter().map(|e| self.axum_paths(&e.path)).collect();
        let groups = group_by_path(self.entries, paths);
        let mut router = axum::Router::new();
        for (path, entries) in groups {
            let compress = entries.iter().all(|e| e.compress);
            let group = Arc::new(Group { entries, not_found: not_found.clone(), method_not_allowed: method_not_allowed.clone(), trace });
            let route = axum::routing::any(dispatch).with_state(group);
            router = router.route(&path, if compress { route.layer(compression()) } else { route });
        }
        router
    }
}

/// The entries by axum path, in the order the paths first appear (an entry with two paths is in both).
fn group_by_path(entries: Vec<Entry>, paths: Vec<Vec<String>>) -> Vec<(String, Vec<Entry>)> {
    let mut groups: Vec<(String, Vec<Entry>)> = Vec::new();
    for (e, axum_paths) in entries.into_iter().zip(paths) {
        for p in axum_paths {
            match groups.iter_mut().find(|(path, _)| *path == p) {
                Some((_, group)) => group.push(e.shared()),
                None => groups.push((p, vec![e.shared()])),
            }
        }
    }
    groups
}

/// The requests a table serves: a route with a literal path that matches the request.
#[derive(Clone)]
pub struct Claim {
    entries: Arc<Vec<Entry>>,
}

impl Claim {
    pub fn matches(&self, req: &RouteReq) -> bool {
        let query = decoded_query(req.uri);
        self.entries.iter().any(|e| e.path == req.uri.path() && e.matches_head(req, &query).is_some())
    }
}

impl Entry {
    /// A copy for a second axum path of the same entry.
    fn shared(&self) -> Entry {
        Entry {
            methods: self.methods.clone(),
            path: self.path.clone(),
            queries: self.queries.iter().map(|q| QueryPattern { key: q.key.clone(), value: q.value.clone(), capture: q.capture.clone() }).collect(),
            matchers: self.matchers.clone(),
            handler: self.handler.clone(),
            native: self.native.clone(),
            compress: self.compress,
        }
    }
}

/// gzip of the replies above 1000 bytes at the fastest level (replies that are event streams stay as they are).
fn compression() -> CompressionLayer<impl Predicate> {
    CompressionLayer::new().quality(CompressionLevel::Fastest).compress_when(SizeAbove::new(1000).and(NotForContentType::const_new("text/event-stream")))
}

struct Group {
    entries: Vec<Entry>,
    not_found: Option<HandlerFunc>,
    method_not_allowed: Option<HandlerFunc>,
    trace: Option<TraceCfg>,
}

/// A request for a path no route has.
async fn dispatch_missing(group: &Group, req: Request) -> Response {
    match &group.not_found {
        Some(h) => serve_shim(h.clone(), HashMap::new(), req).await,
        None => missing_reply(false, &req),
    }
}

async fn dispatch(State(group): State<Arc<Group>>, params: RawPathParams, req: Request) -> Response {
    let query = decoded_query(req.uri());
    let head = RouteReq { method: req.method(), uri: req.uri(), headers: req.headers() };
    let mut methodMismatch = false;
    for e in &group.entries {
        methodMismatch |= !e.methods.contains(req.method());
        let Some(mut vars) = e.matches_head(&head, &query) else { continue };
        vars.extend(params.iter().map(|(k, v)| (k.to_string(), v.to_string())));
        if let Some(native) = &e.native {
            let run = |req: Request| native(RestReq::new(req), vars);
            return match group.trace {
                Some(cfg) => traced(cfg, req, run).await,
                None => run(req).await,
            };
        }
        let Some(handler) = &e.handler else { continue };
        return serve_shim(handler.clone(), vars, req).await;
    }
    let fallback = if methodMismatch { &group.method_not_allowed } else { &group.not_found };
    match fallback {
        Some(h) => serve_shim(h.clone(), HashMap::new(), req).await,
        None => missing_reply(methodMismatch, &req),
    }
}

/// The JSON error of a request no route serves: 405 when the path is served for other methods, else 404.
fn missing_reply(methodMismatch: bool, req: &Request) -> Response {
    let (code, description, status) = if methodMismatch {
        ("MethodNotAllowed", "The specified method is not allowed against this resource.", 405)
    } else {
        ("NotFound", "The requested API does not exist.", 404)
    };
    let err = APIError { Code: code.to_string(), Description: description.to_string(), HTTPStatusCode: status, ..Default::default() };
    super::json_error(&s3lite_ctx::Ctx::background(), err, req.uri().path())
}
