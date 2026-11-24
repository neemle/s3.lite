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
    /// Set when the test is done: the watchdog of the lock stops looking.
    done: Arc<AtomicBool>,
}

/// The longest a test may hold the environment lock. Every other test of the binary waits for it, so one that never ends would
/// hang the whole run for good; it is stopped with the name of the culprit instead.
const ENV_LOCK_LIMIT: Duration = Duration::from_secs(180);

fn watch_the_lock(done: Arc<AtomicBool>) {
    let test = std::thread::current().name().unwrap_or("a test").to_string();
    std::thread::spawn(move || {
        let deadline = Instant::now() + ENV_LOCK_LIMIT;
        while Instant::now() < deadline {
            if done.load(Ordering::SeqCst) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        eprintln!("the test {test} holds the environment lock for more than {ENV_LOCK_LIMIT:?}: stopped");
        std::process::abort();
    });
}

impl Env {
    pub fn set(&mut self, key: &str, value: &str) {
        if of_the_family(key) {
            // an override for the readers of the process, never a change of the environment of a process that runs threads
            s3lite_kernel::pkg::envname::override_var(key, Some(value));
        } else {
            // a variable of a library (the TLS roots) is read by the library itself, from the process environment
            // FIXME: Audit that the environment access only happens in single-threaded code.
            unsafe { std::env::set_var(key, value) };
        }
        self.keys.push(key.to_string());
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        self.done.store(true, Ordering::SeqCst);
        for k in &self.keys {
            if of_the_family(k) {
                s3lite_kernel::pkg::envname::drop_override(k);
            } else {
                // FIXME: Audit that the environment access only happens in single-threaded code.
                unsafe { std::env::remove_var(k) };
            }
        }
    }
}

/// The variables of the process that its own readers look up (the others belong to libraries).
fn of_the_family(key: &str) -> bool {
    ["S3LITE_", "MINIO_", "SILO_"].iter().any(|prefix| key.starts_with(prefix))
}

pub fn env_with(pairs: &[(&str, &str)]) -> Env {
    let guard = env::lock_set_env();
    env::set_env_on();
    let done = Arc::new(AtomicBool::new(false));
    watch_the_lock(done.clone());
    let mut test_env = Env { _guard: guard, keys: Vec::new(), done };
    for (k, value) in pairs {
        test_env.set(k, value);
    }
    test_env
}

pub fn clean() -> Env {
    env_with(&[])
}

/// A put event for `bucket/key`.
pub fn ev(bucket: &str, key: &str) -> Event {
    let mut test_event = Event::default();
    test_event.event_name = s3lite_bucket_rules::internal::event::OBJECT_CREATED_PUT;
    test_event.event_version = "2.0".to_string();
    test_event.event_source = "aws:s3".to_string();
    test_event.s3.bucket.name = bucket.to_string();
    test_event.s3.object.key = key.to_string();
    test_event
}

pub fn tid(id: &str, name: &str) -> TargetID {
    TargetID { id: id.to_string(), name: name.to_string() }
}

/// A target that records what it was asked to do.
pub struct FakeTarget {
    pub id: TargetID,
    pub saved: Mutex<Vec<Event>>,
    pub fail: AtomicBool,
    pub inactive: AtomicBool,
    pub panic_on_save: AtomicBool,
    pub closes: AtomicUsize,
    pub store: Option<Arc<dyn Store<Event>>>,
}

impl FakeTarget {
    pub fn new(id: &str) -> Arc<FakeTarget> {
        Arc::new(FakeTarget { id: tid(id, "fake"), saved: Mutex::new(Vec::new()), fail: AtomicBool::new(false), inactive: AtomicBool::new(false), panic_on_save: AtomicBool::new(false), closes: AtomicUsize::new(0), store: None })
    }

    pub fn with_store(id: &str, store: Arc<dyn Store<Event>>) -> Arc<FakeTarget> {
        Arc::new(FakeTarget { id: tid(id, "fake"), saved: Mutex::new(Vec::new()), fail: AtomicBool::new(false), inactive: AtomicBool::new(false), panic_on_save: AtomicBool::new(false), closes: AtomicUsize::new(0), store: Some(store) })
    }

    pub fn saved_keys(&self) -> Vec<String> {
        self.saved.lock().iter().map(|saved| saved.s3.object.key.clone()).collect()
    }
}

impl EventTarget for FakeTarget {
    fn id(&self) -> TargetID {
        self.id.clone()
    }
    fn is_active(&self) -> Result<bool> {
        if self.fail.load(Ordering::SeqCst) {
            anyhow::bail!("target {} is down", self.id);
        }
        Ok(!self.inactive.load(Ordering::SeqCst))
    }
    fn save(&self, event: Event) -> Result<()> {
        if self.panic_on_save.load(Ordering::SeqCst) {
            panic!("target {} exploded", self.id);
        }
        if self.fail.load(Ordering::SeqCst) {
            anyhow::bail!("target {} is down", self.id);
        }
        self.saved.lock().push(event);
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
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let test_temp_dir = std::env::temp_dir().join(format!("s3lite-notify-{}-{}-{}", std::process::id(), tag, n));
        let _ = std::fs::remove_dir_all(&test_temp_dir);
        std::fs::create_dir_all(&test_temp_dir).unwrap();
        TempDir(test_temp_dir)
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
        self.head.lines().find(|head| head.to_lowercase().starts_with(&prefix)).map(|head| head[prefix.len()..].trim().to_string())
    }
}

/// A minimal HTTP/1.1 server on a free local port that answers every request with the current `status` and records it.
pub struct Server {
    pub url: String,
    pub reqs: Arc<Mutex<Vec<Req>>>,
    pub status: Arc<AtomicU16>,
    /// `(request line prefix, status, body)`: the first entry a request line starts with decides the answer; a request
    /// that matches none gets `status` and no body.
    pub answers: Arc<Mutex<Vec<(String, u16, String)>>>,
    /// While set, a request is read and recorded but the connection is closed without an answer.
    pub hang_up: Arc<AtomicBool>,
}

impl Server {
    /// Requests whose line starts with `prefix` (`GET /index`) are answered with `status` and `body`.
    pub fn answer(&self, prefix: &str, status: u16, body: &str) {
        self.answers.lock().push((prefix.to_string(), status, body.to_string()));
    }
}

pub fn server(status: u16) -> Server {
    let tcp_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/hook", tcp_listener.local_addr().unwrap());
    let reqs = Arc::new(Mutex::new(Vec::new()));
    let state = Arc::new(AtomicU16::new(status));
    let answers: Arc<Mutex<Vec<(String, u16, String)>>> = Arc::default();
    let hang_up = Arc::new(AtomicBool::new(false));
    let (r2, s2, a2, h2) = (reqs.clone(), state.clone(), answers.clone(), hang_up.clone());
    std::thread::spawn(move || {
        for connection in tcp_listener.incoming().flatten() {
            let (r3, s3, a3, h3) = (r2.clone(), s2.clone(), a2.clone(), h2.clone());
            std::thread::spawn(move || serve(connection, r3, s3, a3, h3));
        }
    });
    Server { url, reqs, status: state, answers, hang_up }
}

/// A local address nothing listens on (the listener is closed again).
pub fn dead_addr() -> String {
    let tcp_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let local_addr = tcp_listener.local_addr().unwrap().to_string();
    drop(tcp_listener);
    local_addr
}

fn serve(mut connection: std::net::TcpStream, reqs: Arc<Mutex<Vec<Req>>>, status: Arc<AtomicU16>, answers: Arc<Mutex<Vec<(String, u16, String)>>>, hang_up: Arc<AtomicBool>) {
    let mut buffer: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let Some(split) = find(&buffer, b"\r\n\r\n") else {
            if !read_more(&mut connection, &mut buffer, &mut chunk) {
                return;
            }
            continue;
        };
        let head = String::from_utf8_lossy(&buffer[..split]).to_string();
        let len = head.lines().find_map(|item| item.to_lowercase().strip_prefix("content-length:").map(|map| map.trim().parse::<usize>().unwrap_or(0))).unwrap_or(0);
        while buffer.len() < split + 4 + len {
            if !read_more(&mut connection, &mut buffer, &mut chunk) {
                return;
            }
        }
        let body = String::from_utf8_lossy(&buffer[split + 4..split + 4 + len]).to_string();
        buffer.drain(..split + 4 + len);
        let request_line = head.lines().next().unwrap_or_default().to_string();
        reqs.lock().push(Req { head, body });
        if hang_up.load(Ordering::SeqCst) {
            return;
        }
        let found = answers.lock().iter().find(|(prefix, _, _)| request_line.starts_with(prefix.as_str())).map(|(_, code, text)| (*code, text.clone()));
        let (code, text) = found.unwrap_or_else(|| (status.load(Ordering::SeqCst), String::new()));
        let response = format!("HTTP/1.1 {code} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{text}", text.len());
        if connection.write_all(response.as_bytes()).is_err() {
            return;
        }
    }
}

/// Reads one more chunk from the connection into `buffer`; `false` when the peer closed or the read failed.
fn read_more(connection: &mut std::net::TcpStream, buffer: &mut Vec<u8>, chunk: &mut [u8]) -> bool {
    match connection.read(chunk) {
        Ok(0) | Err(_) => false,
        Ok(n) => {
            buffer.extend_from_slice(&chunk[..n]);
            true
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

/// The process-wide TLS provider the server installs at start-up; the TLS clients of the broker crates need one.
pub fn install_crypto_provider() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
}
