//! Shared fixtures: the environment gate, a recording event target, an event builder, a temp dir and a tiny HTTP server.
use anyhow::Result;
use parking_lot::{Mutex, MutexGuard};
use s3lite_bucket_rules::internal::event::{Event, TargetID};
use s3lite_kernel::pkg::env;
use s3lite_logger::internal::store::{self, Store};
use s3lite_notify::internal::event::EventTarget;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Holds the global environment lock; removes every variable it set when dropped.
pub struct Env {
    _guard: MutexGuard<'static, ()>,
    keys: Vec<String>,
}

impl Env {
    pub fn set(&mut self, key: &str, value: &str) {
        // FIXME: Audit that the environment access only happens in single-threaded code.
        unsafe { std::env::set_var(key, value) };
        self.keys.push(key.to_string());
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        for k in &self.keys {
            // FIXME: Audit that the environment access only happens in single-threaded code.
            unsafe { std::env::remove_var(k) };
        }
    }
}

pub fn env_with(pairs: &[(&str, &str)]) -> Env {
    let guard = env::lock_set_env();
    env::set_env_on();
    let mut e = Env { _guard: guard, keys: Vec::new() };
    for (k, v) in pairs {
        e.set(k, v);
    }
    e
}

pub fn clean() -> Env {
    env_with(&[])
}

/// A put event for `bucket/key`.
pub fn ev(bucket: &str, key: &str) -> Event {
    let mut e = Event::default();
    e.event_name = s3lite_bucket_rules::internal::event::OBJECT_CREATED_PUT;
    e.event_version = "2.0".to_string();
    e.event_source = "aws:s3".to_string();
    e.s3.bucket.name = bucket.to_string();
    e.s3.object.key = key.to_string();
    e
}

pub fn tid(id: &str, name: &str) -> TargetID {
    TargetID { id: id.to_string(), name: name.to_string() }
}

/// A target that records what it was asked to do.
pub struct FakeTarget {
    pub id: TargetID,
    pub saved: Mutex<Vec<Event>>,
    pub fail: AtomicBool,
    pub panic_on_save: AtomicBool,
    pub closes: AtomicUsize,
    pub store: Option<Arc<dyn Store<Event>>>,
}

impl FakeTarget {
    pub fn new(id: &str) -> Arc<FakeTarget> {
        Arc::new(FakeTarget { id: tid(id, "fake"), saved: Mutex::new(Vec::new()), fail: AtomicBool::new(false), panic_on_save: AtomicBool::new(false), closes: AtomicUsize::new(0), store: None })
    }

    pub fn with_store(id: &str, store: Arc<dyn Store<Event>>) -> Arc<FakeTarget> {
        Arc::new(FakeTarget { id: tid(id, "fake"), saved: Mutex::new(Vec::new()), fail: AtomicBool::new(false), panic_on_save: AtomicBool::new(false), closes: AtomicUsize::new(0), store: Some(store) })
    }

    pub fn saved_keys(&self) -> Vec<String> {
        self.saved.lock().iter().map(|e| e.s3.object.key.clone()).collect()
    }
}

impl EventTarget for FakeTarget {
    fn id(&self) -> TargetID {
        self.id.clone()
    }
    fn is_active(&self) -> Result<bool> {
        Ok(true)
    }
    fn save(&self, e: Event) -> Result<()> {
        if self.panic_on_save.load(Ordering::SeqCst) {
            panic!("target {} exploded", self.id);
        }
        if self.fail.load(Ordering::SeqCst) {
            anyhow::bail!("target {} is down", self.id);
        }
        self.saved.lock().push(e);
        Ok(())
    }
    fn send_from_store(&self, _key: store::Key) -> Result<()> {
        Ok(())
    }
    fn close(&self) -> Result<()> {
        self.closes.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    fn store(&self) -> Option<&dyn Store<Event>> {
        self.store.as_deref()
    }
}

/// A fresh empty directory under the system temp dir, removed on drop.
pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new(tag: &str) -> TempDir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::SeqCst);
        let p = std::env::temp_dir().join(format!("s3lite-notify-{}-{}-{}", std::process::id(), tag, n));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        TempDir(p)
    }
    pub fn path(&self) -> String {
        self.0.to_string_lossy().to_string()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// One request the test server received.
#[derive(Clone, Debug)]
pub struct Req {
    pub head: String,
    pub body: String,
}

impl Req {
    pub fn header(&self, name: &str) -> Option<String> {
        let prefix = format!("{}:", name.to_lowercase());
        self.head.lines().find(|l| l.to_lowercase().starts_with(&prefix)).map(|l| l[prefix.len()..].trim().to_string())
    }
}

/// A minimal HTTP/1.1 server on a free local port that answers every request with the current `status` and records it.
pub struct Server {
    pub url: String,
    pub reqs: Arc<Mutex<Vec<Req>>>,
    pub status: Arc<AtomicU16>,
}

pub fn server(status: u16) -> Server {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/hook", l.local_addr().unwrap());
    let reqs = Arc::new(Mutex::new(Vec::new()));
    let state = Arc::new(AtomicU16::new(status));
    let (r2, s2) = (reqs.clone(), state.clone());
    std::thread::spawn(move || {
        for connection in l.incoming().flatten() {
            let (r3, s3) = (r2.clone(), s2.clone());
            std::thread::spawn(move || serve(connection, r3, s3));
        }
    });
    Server { url, reqs, status: state }
}

/// A local address nothing listens on (the listener is closed again).
pub fn dead_addr() -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let a = l.local_addr().unwrap().to_string();
    drop(l);
    a
}

fn serve(mut connection: std::net::TcpStream, reqs: Arc<Mutex<Vec<Req>>>, status: Arc<AtomicU16>) {
    let mut buffer: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let Some(split) = find(&buffer, b"\r\n\r\n") else {
            match connection.read(&mut chunk) {
                Ok(0) | Err(_) => return,
                Ok(n) => {
                    buffer.extend_from_slice(&chunk[..n]);
                    continue;
                }
            }
        };
        let head = String::from_utf8_lossy(&buffer[..split]).to_string();
        let len = head.lines().find_map(|l| l.to_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0))).unwrap_or(0);
        while buffer.len() < split + 4 + len {
            match connection.read(&mut chunk) {
                Ok(0) | Err(_) => return,
                Ok(n) => buffer.extend_from_slice(&chunk[..n]),
            }
        }
        let body = String::from_utf8_lossy(&buffer[split + 4..split + 4 + len]).to_string();
        buffer.drain(..split + 4 + len);
        reqs.lock().push(Req { head, body });
        let response = format!("HTTP/1.1 {} X\r\nContent-Length: 0\r\n\r\n", status.load(Ordering::SeqCst));
        if connection.write_all(response.as_bytes()).is_err() {
            return;
        }
    }
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// Polls `cond` for up to 10 s.
pub fn wait_for(what: &str, cond: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !cond() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

pub fn is_not_connected(err: &anyhow::Error) -> bool {
    err.to_string().contains("not connected to target server/service")
}
