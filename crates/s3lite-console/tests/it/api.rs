//! The `/api/v1` REST contract: login / session, authorization, bucket and object routes, static files.
use crate::doubles::*;
use crate::harness::Console;
use serde_json::json;

async fn root_console() -> (Console, String) {
    let c = Console::start(MemBackend::new()).await;
    let token = c.login(ROOT_ACCESS, ROOT_SECRET).await.expect("root login");
    (c, token)
}

fn put(c: &Console, bucket: &str, key: &str, data: &[u8]) {
    let mut b = c.backend.buckets.lock();
    b.entry(bucket.to_string()).or_default().insert(key.to_string(), Stored { data: data.to_vec(), content_type: "text/plain".into() });
}

#[tokio::test]
async fn login_form_is_announced_without_a_session() {
    let c = Console::start(MemBackend::new()).await;
    let a = c.call("GET", "/api/v1/login", None, None).await;
    assert_eq!(a.status, 200);
    assert_eq!(a.json()["loginStrategy"], "form");
}

#[tokio::test]
async fn wrong_credentials_are_refused_with_401() {
    let c = Console::start(MemBackend::new()).await;
    assert!(c.login(ROOT_ACCESS, "wrong").await.is_none());
    let a = c.call("POST", "/api/v1/login", None, Some(json!({ "accessKey": "nobody", "secretKey": "x" }))).await;
    assert_eq!(a.status, 401);
    assert_eq!(a.json()["message"], "invalid Login");
}

#[tokio::test]
async fn malformed_login_body_is_a_400() {
    let c = Console::start(MemBackend::new()).await;
    let a = c.call("POST", "/api/v1/login", None, None).await;
    assert_eq!(a.status, 400);
    assert_eq!(a.json()["message"], "invalid login request");
}

#[tokio::test]
async fn root_login_sets_an_http_only_session_cookie_and_session_reports_the_owner() {
    let c = Console::start(MemBackend::new()).await;
    let a = c.call("POST", "/api/v1/login", None, Some(json!({ "accessKey": ROOT_ACCESS, "secretKey": ROOT_SECRET }))).await;
    assert_eq!(a.status, 204);
    let cookie = a.headers.get("set-cookie").expect("cookie").to_str().unwrap().to_string();
    assert!(cookie.contains("HttpOnly") && cookie.contains("Path=/"), "cookie: {cookie}");
    let token = cookie.split(';').next().unwrap().split_once('=').unwrap().1.to_string();
    assert_eq!(token.len(), 64, "32 random bytes, hex");

    let s = c.call("GET", "/api/v1/session", Some(&token), None).await;
    assert_eq!(s.status, 200);
    let j = s.json();
    assert_eq!(j["status"], "ok");
    assert_eq!(j["accountAccessKey"], ROOT_ACCESS);
    assert_eq!(j["serverEndPoint"], "http://127.0.0.1:9000");
    assert_eq!(j["permissions"]["console-ui"][0], "admin:*");
}

#[tokio::test]
async fn protected_routes_need_a_live_session() {
    let c = Console::start(MemBackend::new()).await;
    let a = c.call("GET", "/api/v1/buckets", None, None).await;
    assert_eq!(a.status, 401);
    assert_eq!(a.json()["message"], "no session");
    let b = c.call("GET", "/api/v1/buckets", Some("not-a-token"), None).await;
    assert_eq!(b.status, 401);
    assert_eq!(b.json()["message"], "invalid or expired session");
}

#[tokio::test]
async fn logout_ends_the_session() {
    let (c, token) = root_console().await;
    assert_eq!(c.call("GET", "/api/v1/session", Some(&token), None).await.status, 200);
    let out = c.call("POST", "/api/v1/logout", Some(&token), None).await;
    assert_eq!(out.status, 200);
    assert!(out.headers.get("set-cookie").unwrap().to_str().unwrap().contains("Max-Age=0"));
    assert_eq!(c.call("GET", "/api/v1/session", Some(&token), None).await.status, 401);
}

#[tokio::test]
async fn bucket_lifecycle_goes_through_the_backend_port() {
    let (c, token) = root_console().await;
    let made = c.call("POST", "/api/v1/buckets", Some(&token), Some(json!({ "name": "photos", "locking": true, "versioning": { "enabled": true } }))).await;
    assert_eq!(made.status, 200, "{}", made.text());
    assert!(c.backend.calls().contains(&"make_bucket photos locking=true versioning=true".to_string()));

    let list = c.call("GET", "/api/v1/buckets", Some(&token), None).await;
    assert_eq!(list.status, 200);
    let j = list.json();
    assert_eq!(j["total"], 1);
    assert_eq!(j["buckets"][0]["name"], "photos");

    let dup = c.call("POST", "/api/v1/buckets", Some(&token), Some(json!({ "name": "photos" }))).await;
    assert_eq!(dup.status, 409);

    let del = c.call("DELETE", "/api/v1/buckets/photos", Some(&token), None).await;
    assert_eq!(del.status, 204);
    // Go `omitempty`: an empty list has no `total` key
    let empty = c.call("GET", "/api/v1/buckets", Some(&token), None).await.json();
    assert!(empty["total"].is_null(), "{empty}");
    assert_eq!(c.call("DELETE", "/api/v1/buckets/photos", Some(&token), None).await.status, 404);
}

#[tokio::test]
async fn make_bucket_validates_the_request() {
    let (c, token) = root_console().await;
    let empty = c.call("POST", "/api/v1/buckets", Some(&token), Some(json!({ "name": "" }))).await;
    assert_eq!(empty.status, 400);
    assert_eq!(empty.json()["message"], "bucket name is required");
    let bad = c.call("POST", "/api/v1/buckets", Some(&token), Some(json!({ "name": "b", "versioning": true }))).await;
    assert_eq!(bad.status, 400);
    assert!(bad.json()["message"].as_str().unwrap().contains("MakeBucketRequest.versioning"));
    assert!(c.backend.calls().is_empty(), "nothing reached the backend");
}

#[tokio::test]
async fn objects_list_download_metadata_and_delete() {
    let (c, token) = root_console().await;
    put(&c, "docs", "a.txt", b"hello console");
    put(&c, "docs", "dir/b.txt", b"nested");

    let list = c.call("GET", "/api/v1/buckets/docs/objects?recursive=true", Some(&token), None).await;
    assert_eq!(list.status, 200);
    let j = list.json();
    assert_eq!(j["total"], 2);
    let names: Vec<&str> = j["objects"].as_array().unwrap().iter().map(|o| o["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["a.txt", "dir/b.txt"]);
    assert_eq!(j["objects"][0]["size"], 13);

    let dl = c.call("GET", "/api/v1/buckets/docs/objects/download?prefix=a.txt", Some(&token), None).await;
    assert_eq!(dl.status, 200);
    assert_eq!(dl.body, b"hello console");
    let disp = dl.headers.get("content-disposition").expect("content-disposition").to_str().unwrap().to_string();
    assert!(disp.contains("a.txt"), "{disp}");

    let missing = c.call("GET", "/api/v1/buckets/docs/objects/download?prefix=nope", Some(&token), None).await;
    assert_eq!(missing.status, 404);

    let del = c.call("DELETE", "/api/v1/buckets/docs/objects?prefix=a.txt", Some(&token), None).await;
    assert!(del.status == 200 || del.status == 204, "status {}", del.status);
    assert!(c.backend.calls().contains(&"delete_object docs/a.txt recursive=false".to_string()));
    assert_eq!(c.call("GET", "/api/v1/buckets/docs/objects?recursive=true", Some(&token), None).await.json()["total"], 1);
}

#[tokio::test]
async fn a_policy_limited_user_can_read_but_not_delete() {
    let c = Console::start(MemBackend::new()).await;
    put(&c, "docs", "a.txt", b"x");
    let token = c.login(USER_ACCESS, USER_SECRET).await.expect("user login");
    let list = c.call("GET", "/api/v1/buckets", Some(&token), None).await;
    assert_eq!(list.status, 200);
    assert_eq!(list.json()["buckets"][0]["name"], "docs");
    let del = c.call("DELETE", "/api/v1/buckets/docs", Some(&token), None).await;
    assert_eq!(del.status, 403);
    assert_eq!(del.json()["message"], "Access Denied.");
    assert!(!c.backend.calls().iter().any(|s| s.starts_with("delete_bucket")), "the denied call never reached the backend");
}

#[tokio::test]
async fn unknown_api_routes_are_not_found_and_other_methods_on_static_paths_are_refused() {
    let (c, token) = root_console().await;
    let a = c.call("GET", "/api/v1/no-such-route", Some(&token), None).await;
    assert_eq!(a.status, 404);
    let p = c.call("POST", "/browser", None, None).await;
    assert_eq!(p.status, 405);
    assert_eq!(p.text(), "method not allowed");
}

#[tokio::test]
async fn the_angular_index_is_served_from_the_static_directory() {
    let c = Console::start(MemBackend::new()).await;
    let a = c.call("GET", "/", None, None).await;
    assert_eq!(a.status, 200);
    assert_eq!(a.text(), "<html>console</html>");
}

#[tokio::test]
async fn static_paths_cannot_escape_the_static_directory() {
    let c = Console::start(MemBackend::new()).await;
    for p in ["/../Cargo.toml", "/%2e%2e/%2e%2e/etc/passwd", "/..%2f..%2fsecret"] {
        let a = c.call("GET", p, None, None).await;
        // an unknown path falls back to the Angular index (client side routing); it must never be a file outside the dir
        assert!(a.status != 200 || a.text() == "<html>console</html>", "{p} served {:?}", a.text());
        assert!(!a.text().contains("root:") && !a.text().contains("[package]"), "{p} leaked a file");
    }
}

fn login_body(access: &str, secret: &str) -> Option<serde_json::Value> {
    Some(json!({ "accessKey": access, "secretKey": secret }))
}

/// Fires `n` wrong-password logins at once and returns the statuses.
async fn wrong_password_burst(c: &Console, n: usize, headers: &[(&str, &str)]) -> Vec<u16> {
    let calls = (0..n).map(|_| c.call_with("POST", "/api/v1/login", None, login_body(ROOT_ACCESS, "wrong"), headers));
    futures::future::join_all(calls).await.into_iter().map(|a| a.status).collect()
}

#[tokio::test]
async fn a_burst_of_wrong_passwords_is_throttled_with_429_and_retry_after() {
    let c = Console::start(MemBackend::new()).await;
    let statuses = wrong_password_burst(&c, 30, &[]).await;
    assert_eq!(statuses.iter().filter(|s| **s == 401).count(), 20, "the burst is refused as wrong credentials: {statuses:?}");
    assert_eq!(statuses.iter().filter(|s| **s == 429).count(), 10, "the rest is throttled: {statuses:?}");
    let a = c.call("POST", "/api/v1/login", None, login_body(ROOT_ACCESS, ROOT_SECRET)).await;
    assert_eq!(a.status, 429, "a throttled source is refused even with the right password");
    let retry: u64 = a.headers.get("retry-after").expect("Retry-After").to_str().unwrap().parse().unwrap();
    assert!((1..=6).contains(&retry), "retry-after {retry}");
    assert_eq!(a.json()["message"], "too many login attempts, try again later");
}

#[tokio::test]
async fn correct_logins_work_until_the_source_is_throttled() {
    let c = Console::start(MemBackend::new()).await;
    for _ in 0..5 {
        assert!(c.login(ROOT_ACCESS, ROOT_SECRET).await.is_some());
    }
}

struct ProxyEnv;
impl s3lite_console::env::ConsoleEnv for ProxyEnv {
    fn is_trusted_proxy(&self, ip: &str) -> bool {
        ip == "127.0.0.1"
    }
}

#[tokio::test]
async fn behind_a_trusted_proxy_every_forwarded_client_has_its_own_bucket() {
    let c = Console::start_with(MemBackend::new(), |app| app.with_env(std::sync::Arc::new(ProxyEnv))).await;
    let first = wrong_password_burst(&c, 30, &[("X-Forwarded-For", "198.51.100.1")]).await;
    assert!(first.contains(&429), "the first client is throttled: {first:?}");
    let other = wrong_password_burst(&c, 5, &[("X-Forwarded-For", "198.51.100.2")]).await;
    assert!(other.iter().all(|s| *s == 401), "another client is not: {other:?}");
}

#[tokio::test]
async fn forwarded_headers_of_an_untrusted_peer_cannot_dodge_the_throttle() {
    let c = Console::start(MemBackend::new()).await;
    let first = wrong_password_burst(&c, 30, &[("X-Forwarded-For", "198.51.100.1")]).await;
    assert!(first.contains(&429), "{first:?}");
    let spoofed = wrong_password_burst(&c, 3, &[("X-Forwarded-For", "198.51.100.77"), ("X-Real-IP", "198.51.100.78")]).await;
    assert!(spoofed.iter().all(|s| *s == 429), "{spoofed:?}");
}
