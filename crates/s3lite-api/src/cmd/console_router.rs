//! The web console: the static files of the front end, served from a directory on the management listener under `/_console`.
//!
//! The path cannot be a bucket (a bucket name does not start with an underscore), so it never takes a request of the S3 API,
//! and the page shares its origin with the S3 API and with `/api/v1`: the browser needs no CORS. A path that is not a file and
//! has no extension is a route of the single page application and answers its `index.html`.
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::response::Response;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The path prefix of the console.
pub(crate) const CONSOLE_PREFIX: &str = "/_console";

/// What a page may load: itself, inline styles of the framework, images and the S3 API of the same or of another origin.
const CONTENT_SECURITY_POLICY: &str = "default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; connect-src 'self' http: https:; frame-ancestors 'none'; base-uri 'self'; form-action 'self'";

#[derive(Clone)]
struct ConsoleFiles {
    root: Arc<PathBuf>,
}

/// The router of the console for the files under `root`.
pub(crate) fn console_router(root: PathBuf) -> axum::Router {
    axum::Router::new().fallback(serve).with_state(ConsoleFiles { root: Arc::new(root) })
}

/// Whether `root` holds a console that can be served: a directory with an `index.html`.
pub fn is_console_dir(root: &Path) -> bool {
    root.join("index.html").is_file()
}

async fn serve(State(files): State<ConsoleFiles>, request: Request) -> Response {
    let head = match *request.method() {
        Method::GET => false,
        Method::HEAD => true,
        _ => return with_status(StatusCode::METHOD_NOT_ALLOWED, "method not allowed", &[(header::ALLOW, "GET, HEAD")]),
    };
    let Some(rest) = request.uri().path().strip_prefix(CONSOLE_PREFIX) else {
        return with_status(StatusCode::NOT_FOUND, "not found", &[]);
    };
    if rest.is_empty() {
        return with_status(StatusCode::PERMANENT_REDIRECT, "", &[(header::LOCATION, "/_console/")]);
    }
    if !rest.starts_with('/') {
        return with_status(StatusCode::NOT_FOUND, "not found", &[]);
    }
    match resolve(&files.root, rest).await {
        Some(file) => respond(&file, head).await,
        None => with_status(StatusCode::NOT_FOUND, "not found", &[]),
    }
}

/// The file that answers a path below the prefix: the file itself, or `index.html` for a route of the application.
async fn resolve(root: &Path, rest: &str) -> Option<PathBuf> {
    let decoded = percent_encoding::percent_decode_str(rest).decode_utf8().ok()?;
    if decoded.contains(['\0', '\\']) {
        return None;
    }
    let segments: Vec<&str> = decoded.split('/').filter(|segment| !segment.is_empty()).collect();
    if segments.iter().any(|segment| *segment == "." || *segment == "..") {
        return None;
    }
    let root = tokio::fs::canonicalize(root).await.ok()?;
    let mut candidate = root.clone();
    candidate.extend(&segments);
    // A link out of the directory is not followed.
    if let Ok(found) = tokio::fs::canonicalize(&candidate).await
        && found.starts_with(&root)
        && found.is_file()
    {
        return Some(found);
    }
    let is_route = segments.last().is_none_or(|last| !last.contains('.'));
    is_route.then(|| root.join("index.html"))
}

async fn respond(file: &Path, head: bool) -> Response {
    let Ok(bytes) = tokio::fs::read(file).await else {
        return with_status(StatusCode::INTERNAL_SERVER_ERROR, "unable to read the file", &[]);
    };
    let name = file.file_name().and_then(|name| name.to_str()).unwrap_or_default();
    let is_index = name == "index.html";
    let length = bytes.len();
    let mut response = Response::new(if head { Body::empty() } else { Body::from(bytes) });
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type(name)));
    headers.insert(header::CONTENT_LENGTH, HeaderValue::from(length));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(if is_index { "no-cache" } else { "public, max-age=3600" }));
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    if is_index {
        headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(CONTENT_SECURITY_POLICY));
    }
    response
}

fn with_status(status: StatusCode, body: &'static str, headers: &[(header::HeaderName, &'static str)]) -> Response {
    let mut response = Response::new(Body::from(body));
    *response.status_mut() = status;
    for (name, value) in headers {
        response.headers_mut().insert(name.clone(), HeaderValue::from_static(value));
    }
    response
}

#[cfg(test)]
mod tests;

/// The media type of a file of the front end by its extension.
fn content_type(name: &str) -> &'static str {
    match name.rsplit_once('.').map(|(_, extension)| extension.to_ascii_lowercase()).as_deref() {
        Some("html") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json" | "map") => "application/json",
        Some("webmanifest") => "application/manifest+json",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("ico") => "image/x-icon",
        Some("woff") => "font/woff",
        Some("woff2") => "font/woff2",
        Some("ttf") => "font/ttf",
        Some("txt") => "text/plain; charset=utf-8",
        Some("wasm") => "application/wasm",
        _ => "application/octet-stream",
    }
}
