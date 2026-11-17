//! A console server on a random loopback port and a small HTTP client for it.
#![allow(dead_code)]
use crate::doubles::{MemBackend, MemIam};
use s3lite_console::console::server;
use s3lite_console::console::ConsoleApp;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

pub struct Console {
    pub base: String,
    pub backend: Arc<MemBackend>,
    stop: CancellationToken,
    client: reqwest::Client,
}

pub struct Answer {
    pub status: u16,
    pub headers: reqwest::header::HeaderMap,
    pub body: Vec<u8>,
}

impl Answer {
    pub fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body).unwrap_or_else(|e| panic!("body is not JSON ({e}): {:?}", String::from_utf8_lossy(&self.body)))
    }
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

impl Console {
    /// start serves a fresh console over `backend` from a static directory holding one index.html.
    pub async fn start(backend: Arc<MemBackend>) -> Console {
        Console::start_with(backend, |app| app).await
    }

    /// start_with is `start` over an app the caller adjusts (environment, login gate).
    pub async fn start_with(backend: Arc<MemBackend>, adjust: impl FnOnce(ConsoleApp) -> ConsoleApp) -> Console {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("s3lite-console-it-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("static dir");
        std::fs::write(dir.join("index.html"), "<html>console</html>").expect("index.html");
        let app = Arc::new(adjust(ConsoleApp::new(backend.clone(), Arc::new(MemIam), dir)));
        let listener = server::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let stop = CancellationToken::new();
        server::start(listener, app, stop.clone()).expect("start");
        Console { base: format!("http://{addr}"), backend, stop, client: reqwest::Client::new() }
    }

    pub async fn call(&self, method: &str, path: &str, token: Option<&str>, body: Option<serde_json::Value>) -> Answer {
        self.call_with(method, path, token, body, &[]).await
    }

    /// call_with is `call` with extra request headers.
    pub async fn call_with(&self, method: &str, path: &str, token: Option<&str>, body: Option<serde_json::Value>, headers: &[(&str, &str)]) -> Answer {
        let m = reqwest::Method::from_bytes(method.as_bytes()).expect("method");
        let mut rb = self.client.request(m, format!("{}{}", self.base, path));
        for (k, v) in headers {
            rb = rb.header(*k, *v);
        }
        if let Some(t) = token {
            rb = rb.header("Authorization", format!("Bearer {t}"));
        }
        if let Some(b) = body {
            rb = rb.header("Content-Type", "application/json").body(b.to_string());
        }
        let resp = rb.send().await.expect("request");
        let status = resp.status().as_u16();
        let headers = resp.headers().clone();
        let body = resp.bytes().await.expect("body").to_vec();
        Answer { status, headers, body }
    }

    /// login returns the session token of a successful login.
    pub async fn login(&self, access: &str, secret: &str) -> Option<String> {
        let a = self.call("POST", "/api/v1/login", None, Some(serde_json::json!({ "accessKey": access, "secretKey": secret }))).await;
        if a.status != 204 {
            return None;
        }
        let cookie = a.headers.get("set-cookie")?.to_str().ok()?.to_string();
        let first = cookie.split(';').next()?;
        Some(first.split_once('=')?.1.to_string())
    }
}

impl Drop for Console {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}
