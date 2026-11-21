//! The console files: what a path answers, how a path that leaves the directory is refused, and the headers of a page.
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use tower::ServiceExt;

static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// A directory with a small front end in it, removed when the test ends.
struct Site {
    root: PathBuf,
}

impl Site {
    fn new() -> Site {
        let root = std::env::temp_dir().join(format!("s3lite-console-{}-{}", std::process::id(), COUNTER.fetch_add(1, Ordering::SeqCst)));
        std::fs::create_dir_all(root.join("assets")).unwrap();
        std::fs::write(root.join("index.html"), "<html>console</html>").unwrap();
        std::fs::write(root.join("main-ABC123.js"), "console.log(1)").unwrap();
        std::fs::write(root.join("assets").join("logo.svg"), "<svg/>").unwrap();
        std::fs::write(root.join("assets").join("data.bin"), [0u8, 1, 2]).unwrap();
        // Outside of the served directory.
        std::fs::write(root.join("..").join(format!("{}-secret.txt", root.file_name().unwrap().to_string_lossy())), "secret").unwrap();
        Site { root }
    }

    fn secret(&self) -> PathBuf {
        self.root.join("..").join(format!("{}-secret.txt", self.root.file_name().unwrap().to_string_lossy()))
    }

    async fn ask(&self, method: &str, path: &str) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
        let request = Request::builder().method(method).uri(path).body(Body::empty()).unwrap();
        let response = console_router(self.root.clone()).oneshot(request).await.unwrap();
        let (parts, body) = response.into_parts();
        (parts.status, parts.headers, axum::body::to_bytes(body, 1 << 20).await.unwrap().to_vec())
    }

    async fn get(&self, path: &str) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
        self.ask("GET", path).await
    }
}

impl Drop for Site {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.secret());
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn header<'a>(headers: &'a axum::http::HeaderMap, name: &str) -> &'a str {
    headers.get(name).and_then(|value| value.to_str().ok()).unwrap_or_default()
}

#[tokio::test]
async fn the_index_is_the_page_of_the_console_and_is_not_cached() {
    let site = Site::new();
    for path in ["/_console/", "/_console/index.html"] {
        let (status, headers, body) = site.get(path).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(body, b"<html>console</html>");
        assert_eq!(header(&headers, "content-type"), "text/html; charset=utf-8");
        assert_eq!(header(&headers, "cache-control"), "no-cache");
        assert_eq!(header(&headers, "content-length"), "20");
        assert!(header(&headers, "content-security-policy").contains("frame-ancestors 'none'"));
        assert_eq!(header(&headers, "x-content-type-options"), "nosniff");
        assert_eq!(header(&headers, "referrer-policy"), "no-referrer");
    }
}

#[tokio::test]
async fn an_asset_is_served_with_its_media_type_and_is_cached() {
    let site = Site::new();
    let (status, headers, body) = site.get("/_console/main-ABC123.js").await;
    assert_eq!((status, body), (StatusCode::OK, b"console.log(1)".to_vec()));
    assert_eq!(header(&headers, "content-type"), "text/javascript; charset=utf-8");
    assert_eq!(header(&headers, "cache-control"), "public, max-age=3600");
    assert!(headers.get("content-security-policy").is_none(), "only the page carries the policy");
    let (_, headers, body) = site.get("/_console/assets/logo.svg").await;
    assert_eq!((header(&headers, "content-type"), body), ("image/svg+xml", b"<svg/>".to_vec()));
    let (_, headers, _) = site.get("/_console/assets/data.bin").await;
    assert_eq!(header(&headers, "content-type"), "application/octet-stream");
}

#[tokio::test]
async fn a_route_of_the_application_answers_the_index() {
    let site = Site::new();
    for path in ["/_console/objects", "/_console/objects/photos/2024", "/_console/admin/users/", "/_console/assets"] {
        let (status, headers, body) = site.get(path).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(body, b"<html>console</html>", "{path}");
        assert_eq!(header(&headers, "content-type"), "text/html; charset=utf-8");
    }
}

#[tokio::test]
async fn a_missing_file_with_an_extension_is_not_found() {
    let site = Site::new();
    for path in ["/_console/missing.js", "/_console/assets/missing.png"] {
        assert_eq!(site.get(path).await.0, StatusCode::NOT_FOUND, "{path}");
    }
}

#[tokio::test]
async fn a_path_that_leaves_the_directory_is_not_found() {
    let site = Site::new();
    let secret = site.secret();
    let secret = secret.file_name().unwrap().to_string_lossy().into_owned();
    for path in [
        format!("/_console/../{secret}"),
        format!("/_console/%2e%2e/{secret}"),
        format!("/_console/assets/%2E%2E/%2e%2e/{secret}"),
        format!("/_console/..%5C{secret}"),
        "/_console/a%5Cb".to_string(),
        "/_console/a%00b".to_string(),
        "/_console/%ff".to_string(),
        "/_console/./index.html".to_string(),
    ] {
        let (status, _, body) = site.get(&path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        assert!(!String::from_utf8_lossy(&body).contains("secret"), "{path}");
    }
}

#[cfg(unix)]
#[tokio::test]
async fn a_link_out_of_the_directory_is_not_followed() {
    let site = Site::new();
    std::os::unix::fs::symlink(site.secret(), site.root.join("leak.txt")).unwrap();
    std::os::unix::fs::symlink(site.root.join(".."), site.root.join("up")).unwrap();
    for path in ["/_console/leak.txt", "/_console/up/passwd.txt"] {
        let (status, _, body) = site.get(path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        assert!(!String::from_utf8_lossy(&body).contains("secret"), "{path}");
    }
    // A link inside of the directory is.
    std::os::unix::fs::symlink(site.root.join("main-ABC123.js"), site.root.join("alias.js")).unwrap();
    assert_eq!(site.get("/_console/alias.js").await.2, b"console.log(1)");
}

#[tokio::test]
async fn the_prefix_without_a_slash_goes_to_the_directory_and_other_paths_are_not_found() {
    let site = Site::new();
    let (status, headers, _) = site.get("/_console").await;
    assert_eq!((status, header(&headers, "location")), (StatusCode::PERMANENT_REDIRECT, "/_console/"));
    for path in ["/_consolex", "/_consolex/index.html", "/other", "/", "/photos/cat.png"] {
        assert_eq!(site.get(path).await.0, StatusCode::NOT_FOUND, "{path}");
    }
}

#[tokio::test]
async fn only_get_and_head_are_served() {
    let site = Site::new();
    for method in ["POST", "PUT", "DELETE", "PATCH"] {
        let (status, headers, _) = site.ask(method, "/_console/").await;
        assert_eq!((status, header(&headers, "allow")), (StatusCode::METHOD_NOT_ALLOWED, "GET, HEAD"), "{method}");
    }
    let (status, headers, body) = site.ask("HEAD", "/_console/main-ABC123.js").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(header(&headers, "content-length"), "14");
    assert!(body.is_empty());
}

#[tokio::test]
async fn a_directory_named_like_a_file_is_not_served_and_a_vanished_file_is_an_error() {
    let site = Site::new();
    std::fs::create_dir(site.root.join("odd.js")).unwrap();
    assert_eq!(site.get("/_console/odd.js").await.0, StatusCode::NOT_FOUND);
    let response = respond(&site.root.join("gone.js"), false).await;
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
}

#[tokio::test]
async fn a_root_that_does_not_exist_serves_nothing() {
    let absent = std::env::temp_dir().join("s3lite-console-absent-directory");
    let request = Request::builder().uri("/_console/").body(Body::empty()).unwrap();
    let response = console_router(absent).oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[test]
fn a_directory_is_a_console_when_it_holds_an_index() {
    let site = Site::new();
    assert!(is_console_dir(&site.root));
    assert!(!is_console_dir(&site.root.join("assets")));
    assert!(!is_console_dir(&site.root.join("absent")));
}

#[test]
fn the_media_type_follows_the_extension() {
    for (name, expected) in [
        ("a.html", "text/html; charset=utf-8"),
        ("a.JS", "text/javascript; charset=utf-8"),
        ("a.mjs", "text/javascript; charset=utf-8"),
        ("a.css", "text/css; charset=utf-8"),
        ("a.json", "application/json"),
        ("a.js.map", "application/json"),
        ("a.webmanifest", "application/manifest+json"),
        ("a.svg", "image/svg+xml"),
        ("a.png", "image/png"),
        ("a.jpg", "image/jpeg"),
        ("a.jpeg", "image/jpeg"),
        ("a.gif", "image/gif"),
        ("a.webp", "image/webp"),
        ("a.ico", "image/x-icon"),
        ("a.woff", "font/woff"),
        ("a.woff2", "font/woff2"),
        ("a.ttf", "font/ttf"),
        ("a.txt", "text/plain; charset=utf-8"),
        ("a.wasm", "application/wasm"),
        ("a.unknown", "application/octet-stream"),
        ("noextension", "application/octet-stream"),
    ] {
        assert_eq!(content_type(name), expected, "{name}");
    }
}

#[test]
fn the_surface_claims_the_console_paths_and_no_bucket_path() {
    let site = Site::new();
    let surface = crate::cmd::console_surface(site.root.clone());
    let headers = axum::http::HeaderMap::new();
    for (path, claimed) in [("/_console", true), ("/_console/", true), ("/_console/objects", true), ("/photos/cat.png", false), ("/", false), ("/api/v1/info", false)] {
        assert_eq!(surface.claims(&Method::GET, &path.parse().unwrap(), &headers), claimed, "{path}");
    }
}
