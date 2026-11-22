//! Route tables of the admin-class surfaces (the `/api/v1` families, STS): a table keeps the registration order and the
//! matching rules (method, path template, query patterns with captures, matcher functions: the first route that matches wins)
//! and is served by axum: one axum route per path and a dispatcher that picks the entry. Compression is a tower layer on the
//! paths that may be compressed.
use super::trace::{TraceCfg, traced};
use super::RestReq;
use s3lite_types::reloc::api_errors::APIError;
use axum::extract::{RawPathParams, Request, State};
use axum::response::Response;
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
pub(crate) type Native = Arc<dyn Fn(RestReq, HashMap<String, String>) -> futures::future::BoxFuture<'static, Response> + Send + Sync>;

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
    native: Option<Native>,
    compress: bool,
}

/// A query value template of the old routers: a literal, or `{name:regex}`.
fn query_pattern(key: &str, template: &str) -> QueryPattern {
    let (capture, re) = match template.strip_prefix('{').and_then(|inner| inner.strip_suffix('}')) {
        Some(inner) => match inner.split_once(':') {
            Some((name, re)) => (Some(name.to_string()), re.to_string()),
            None => (Some(inner.to_string()), ".*".to_string()),
        },
        None => (None, regex::escape(template)),
    };
    let value = Regex::new(&format!("^(?:{re})$")).expect("route query pattern");
    QueryPattern { key: key.to_string(), value, capture }
}

impl Entry {
    /// Adds query patterns, as `key, template` pairs.
    pub(crate) fn queries(&mut self, pairs: &[&str]) -> &mut Entry {
        self.queries.extend(pairs.chunks_exact(2).map(|kv| query_pattern(kv[0], kv[1])));
        self
    }

    /// Adds a condition on the request head.
    pub(crate) fn matcher(&mut self, f: impl Fn(&RouteReq) -> bool + Send + Sync + 'static) -> &mut Entry {
        self.matchers.push(Arc::new(f));
        self
    }

    /// The handler of the route, written for axum types (see `rest_kit::native`).
    pub fn native(&mut self, handler: Native) -> &mut Entry {
        self.native = Some(handler);
        self
    }

    /// The reply of this route is streamed or already compressed: no compression layer.
    pub(crate) fn no_compress(&mut self) -> &mut Entry {
        self.compress = false;
        self
    }

    /// The variables the queries capture when all patterns match.
    fn match_queries(&self, query: &[(String, String)]) -> Option<HashMap<String, String>> {
        let mut vars = HashMap::new();
        for pattern in &self.queries {
            let value = query.iter().find(|(k, text)| *k == pattern.key && pattern.value.is_match(text)).map(|(_, text)| text)?;
            if let Some(name) = &pattern.capture {
                vars.insert(name.clone(), value.clone());
            }
        }
        Some(vars)
    }

    fn matches_head(&self, request: &RouteReq, query: &[(String, String)]) -> Option<HashMap<String, String>> {
        (self.methods.contains(request.method) && self.matchers.iter().all(|matcher| matcher(request))).then(|| self.match_queries(query)).flatten()
    }
}

/// The routes of one surface under a path prefix.
pub(crate) struct RouteTable {
    prefix: String,
    entries: Vec<Entry>,
    trace: Option<TraceCfg>,
}

fn decoded_query(uri: &Uri) -> Vec<(String, String)> {
    uri.query().map(|query| url::form_urlencoded::parse(query.as_bytes()).into_owned().collect()).unwrap_or_default()
}

impl RouteTable {
    pub fn new(prefix: &str) -> RouteTable {
        RouteTable { prefix: prefix.to_string(), entries: Vec::new(), trace: None }
    }

    /// A new route for the methods and the path (below the prefix; `{name}` is a path variable, `{name:.*}` the rest).
    pub(crate) fn route(&mut self, methods: &[Method], path: &str) -> &mut Entry {
        let index = self.entries.len();
        self.entries.push(Entry { methods: methods.to_vec(), path: path.to_string(), queries: Vec::new(), matchers: Vec::new(), native: None, compress: true });
        &mut self.entries[index]
    }

    /// Traces (and counts) the calls of the handlers.
    pub(crate) fn traced(&mut self, config: TraceCfg) {
        self.trace = Some(config);
    }

    /// What the table claims, for a surface that shares its path space with another (the routes have literal paths).
    pub(crate) fn claim(&self) -> Claim {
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
    pub(crate) fn into_router(self) -> axum::Router {
        self.into_routes().fallback(dispatch_missing)
    }

    /// The axum router of the routes only (to be merged into a router that has the fallback).
    pub(crate) fn into_routes(self) -> axum::Router {
        let trace = self.trace;
        let paths: Vec<Vec<String>> = self.entries.iter().map(|entry| self.axum_paths(&entry.path)).collect();
        let groups = group_by_path(self.entries, paths);
        let mut router = axum::Router::new();
        for (path, entries) in groups {
            let compress = entries.iter().all(|entry| entry.compress);
            let group = Arc::new(Group { entries, trace });
            let route = axum::routing::any(dispatch).with_state(group);
            router = router.route(&path, if compress { route.layer(compression()) } else { route });
        }
        router
    }
}

/// The entries by axum path, in the order the paths first appear (an entry with two paths is in both).
fn group_by_path(entries: Vec<Entry>, paths: Vec<Vec<String>>) -> Vec<(String, Vec<Entry>)> {
    let mut groups: Vec<(String, Vec<Entry>)> = Vec::new();
    for (entry, axum_paths) in entries.into_iter().zip(paths) {
        for axum_path in axum_paths {
            match groups.iter_mut().find(|(path, _)| *path == axum_path) {
                Some((_, group)) => group.push(entry.shared()),
                None => groups.push((axum_path, vec![entry.shared()])),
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
    pub fn matches(&self, request: &RouteReq) -> bool {
        let query = decoded_query(request.uri);
        self.entries.iter().any(|entry| entry.path == request.uri.path() && entry.matches_head(request, &query).is_some())
    }
}

impl Entry {
    /// A copy for a second axum path of the same entry.
    fn shared(&self) -> Entry {
        Entry {
            methods: self.methods.clone(),
            path: self.path.clone(),
            queries: self.queries.iter().map(|pattern| QueryPattern { key: pattern.key.clone(), value: pattern.value.clone(), capture: pattern.capture.clone() }).collect(),
            matchers: self.matchers.clone(),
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
    trace: Option<TraceCfg>,
}

/// A request for a path no route has.
async fn dispatch_missing(req: Request) -> Response {
    missing_reply(false, &req)
}

async fn dispatch(State(group): State<Arc<Group>>, parameters: RawPathParams, req: Request) -> Response {
    let query = decoded_query(req.uri());
    let head = RouteReq { method: req.method(), uri: req.uri(), headers: req.headers() };
    let mut method_mismatch = false;
    for entry in &group.entries {
        method_mismatch |= !entry.methods.contains(req.method());
        let Some(mut vars) = entry.matches_head(&head, &query) else { continue };
        vars.extend(parameters.iter().map(|(k, value)| (k.to_string(), value.to_string())));
        if let Some(native) = &entry.native {
            let run = |req: Request| native(RestReq::new(req), vars);
            return match group.trace {
                Some(config) => traced(config, req, run).await,
                None => run(req).await,
            };
        }
    }
    missing_reply(method_mismatch, &req)
}

/// The JSON error of a request no route serves: 405 when the path is served for other methods, else 404.
fn missing_reply(method_mismatch: bool, req: &Request) -> Response {
    let (code, description, status) = if method_mismatch {
        ("MethodNotAllowed", "The specified method is not allowed against this resource.", 405)
    } else {
        ("NotFound", "The requested API does not exist.", 404)
    };
    let error = APIError { code: code.to_string(), description: description.to_string(), http_status_code: status, ..Default::default() };
    super::json_error(&s3lite_ctx::Ctx::background(), error, req.uri().path())
}
