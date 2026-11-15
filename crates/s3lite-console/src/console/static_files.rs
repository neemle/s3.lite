//! Static file serving of the built Angular console with SPA fallback to index.html.
use super::http::{self, Resp};
use bytes::Bytes;
use std::path::{Component, Path, PathBuf};

/// CONSOLE_DIR_ENV overrides the directory with the built Angular app.
pub const CONSOLE_DIR_ENV: &str = "S3LITE_CONSOLE_DIR";

/// DEFAULT_DIST is the Angular build output below the repository root.
pub const DEFAULT_DIST: &str = "web/ng/dist/s3lite-console/browser";

/// resolve_console_dir picks S3LITE_CONSOLE_DIR, then ./<DEFAULT_DIST>, then <source tree>/<DEFAULT_DIST>.
pub fn resolve_console_dir() -> PathBuf {
    if let Ok(d) = std::env::var(CONSOLE_DIR_ENV) {
        if !d.is_empty() {
            return PathBuf::from(d);
        }
    }
    let local = PathBuf::from(DEFAULT_DIST);
    if local.join("index.html").is_file() {
        return local;
    }
    Path::new(env!("CARGO_MANIFEST_DIR")).join(DEFAULT_DIST)
}

fn content_type(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase().as_str() {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" | "webmanifest" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// safe_join maps a request path below `root`, refusing anything that could leave it.
fn safe_join(root: &Path, request_path: &str) -> Option<PathBuf> {
    let decoded = percent_encoding::percent_decode_str(request_path).decode_utf8().ok()?;
    let mut out = root.to_path_buf();
    for comp in Path::new(decoded.trim_start_matches('/')).components() {
        match comp {
            Component::Normal(c) if !c.to_string_lossy().contains(['\\', ':']) => out.push(c),
            Component::CurDir => {}
            _ => return None,
        }
    }
    Some(out)
}

async fn file_response(path: &Path, no_cache: bool) -> Option<Resp> {
    let data = tokio::fs::read(path).await.ok()?;
    let mut resp = http::with_body(200, content_type(path), http::full_body(Bytes::from(data)));
    http::set_header(&mut resp, "Cache-Control", if no_cache { "no-cache" } else { "public, max-age=3600" });
    Some(resp)
}

fn looks_like_asset(request_path: &str) -> bool {
    request_path.rsplit('/').next().map(|n| n.contains('.')).unwrap_or(false)
}

fn missing_ui(root: &Path) -> Resp {
    let msg = format!(
        "Console UI not found in {}. Build it (npm run build in web/ng) or set {}.",
        root.display(),
        CONSOLE_DIR_ENV
    );
    http::text(503, &msg)
}

/// serve answers GET/HEAD requests for the Angular app.
pub async fn serve(root: &Path, request_path: &str) -> Resp {
    if let Some(p) = safe_join(root, request_path) {
        if p.is_file() {
            if let Some(r) = file_response(&p, p.file_name().map(|n| n == "index.html").unwrap_or(false)).await {
                return r;
            }
        }
    } else {
        return http::text(400, "bad path");
    }
    if looks_like_asset(request_path) {
        return http::text(404, "not found");
    }
    match file_response(&root.join("index.html"), true).await {
        Some(r) => r,
        None => missing_ui(root),
    }
}
