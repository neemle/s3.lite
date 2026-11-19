//! Shared fixtures: the global gate (the kernel's env lock, which also serializes the logger registry), an in-memory
//! log sink and a tiny HTTP server for the webhook target.
use anyhow::Result;
use parking_lot::{Mutex, MutexGuard};
use s3lite_config::internal::config;
use s3lite_ctx::Ctx;
use s3lite_kernel::pkg::env;
use s3lite_logsink::internal::logger::target::loggertypes::{TARGET_HTTP, TargetStats, TargetType};
use s3lite_logsink::internal::logger::{self as logger, LogSink};
use std::any::Any;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

/// Holds the global lock; removes every environment variable it set and resets the registry when dropped.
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

fn reset() {
    logger::SYSTEM_TARGETS.set(vec![]);
    logger::AUDIT_TARGETS.set(vec![]);
    *logger::CONSOLE_TGT.write() = None;
    logger::set_http_hooks(logger::HttpHooks {
        deployment_id: std::sync::Arc::new(String::new),
        server_version: std::sync::Arc::new(String::new),
    });
}

pub fn env_with(pairs: &[(&str, &str)]) -> Env {
    let guard = env::lock_set_env();
    env::set_env_on();
    reset();
    let mut test_env = Env { _guard: guard, keys: Vec::new() };
    for (k, value) in pairs {
        test_env.set(k, value);
    }
    test_env
}

pub fn clean() -> Env {
    env_with(&[])
}

impl Drop for Env {
    fn drop(&mut self) {
        for k in &self.keys {
            // FIXME: Audit that the environment access only happens in single-threaded code.
            unsafe { std::env::remove_var(k) };
        }
        reset();
    }
}

pub fn ctx() -> Ctx {
    Ctx::background()
}

/// `config.Config` with one target of a sub-system: the sub-system defaults with `pairs` set on top (what the config
/// store holds after a config set).
pub fn scfg(subsys: &str, target: &str, pairs: &[(&str, &str)]) -> config::Config {
    let defaults = match subsys {
        sub_sys if sub_sys == config::LOGGER_WEBHOOK_SUB_SYS => logger::DEFAULT_LOGGER_WEBHOOK_KVS.clone(),
        sub_sys if sub_sys == config::AUDIT_WEBHOOK_SUB_SYS => logger::DEFAULT_AUDIT_WEBHOOK_KVS.clone(),
        _ => logger::DEFAULT_AUDIT_KAFKA_KVS.clone(),
    };
    let mut kvs = defaults;
    for (k, value) in pairs {
        kvs.set(k, value);
    }
    let mut test_config = config::Config::default();
    test_config.entry(subsys.to_string()).or_default().insert(target.to_string(), kvs);
    test_config
}

/// A log target that records what it got.
pub struct MemSink {
    pub name: String,
    pub kind: TargetType,
    pub entries: Mutex<Vec<serde_json::Value>>,
    pub panic_on_send: AtomicBool,
    pub panic_on_cancel: AtomicBool,
    pub cancels: AtomicUsize,
}

impl MemSink {
    pub fn new(name: &str, kind: TargetType) -> Arc<MemSink> {
        Arc::new(MemSink {
            name: name.to_string(),
            kind,
            entries: Mutex::new(Vec::new()),
            panic_on_send: AtomicBool::new(false),
            panic_on_cancel: AtomicBool::new(false),
            cancels: AtomicUsize::new(0),
        })
    }
    pub fn http(name: &str) -> Arc<MemSink> {
        MemSink::new(name, TARGET_HTTP)
    }
}

#[async_trait::async_trait]
impl LogSink for MemSink {
    fn string(&self) -> String {
        self.name.clone()
    }
    fn endpoint(&self) -> String {
        String::new()
    }
    fn stats(&self) -> TargetStats {
        TargetStats::default()
    }
    async fn initialize(&self, _ctx: &Ctx) -> Result<()> {
        Ok(())
    }
    fn is_online(&self, _ctx: &Ctx) -> bool {
        true
    }
    fn cancel(&self) {
        self.cancels.fetch_add(1, Ordering::SeqCst);
        if self.panic_on_cancel.load(Ordering::SeqCst) {
            panic!("cancel of {} exploded", self.name);
        }
    }
    fn deliver_entry(&self, _ctx: &Ctx, entry: &dyn Any) -> Result<()> {
        if self.panic_on_send.load(Ordering::SeqCst) {
            panic!("sink {} exploded", self.name);
        }
        if let Some(downcast_ref) = entry.downcast_ref::<s3lite_admin_types::logger::log::Entry>() {
            self.entries.lock().push(serde_json::to_value(downcast_ref)?);
        }
        Ok(())
    }
    fn type_(&self) -> TargetType {
        self.kind
    }
    fn as_any(&self) -> &dyn Any {
        self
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

/// A minimal HTTP/1.1 server on a free local port that answers every POST with `status` and records it.
pub struct Server {
    pub url: String,
    pub reqs: Arc<Mutex<Vec<Req>>>,
}

pub fn server(status: u16) -> Server {
    server_delayed(status, std::time::Duration::ZERO)
}

/// Like `server`, but waits `delay` before answering (a request that is in flight for a while).
pub fn server_delayed(status: u16, delay: std::time::Duration) -> Server {
    let tcp_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/logs", tcp_listener.local_addr().unwrap());
    let reqs = Arc::new(Mutex::new(Vec::new()));
    let r2 = reqs.clone();
    std::thread::spawn(move || {
        for connection in tcp_listener.incoming().flatten() {
            let r3 = r2.clone();
            std::thread::spawn(move || serve(connection, r3, status, delay));
        }
    });
    Server { url, reqs }
}

fn serve(mut connection: std::net::TcpStream, reqs: Arc<Mutex<Vec<Req>>>, status: u16, delay: std::time::Duration) {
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
        let len = content_length(&head);
        while buffer.len() < split + 4 + len {
            match connection.read(&mut chunk) {
                Ok(0) | Err(_) => return,
                Ok(n) => buffer.extend_from_slice(&chunk[..n]),
            }
        }
        let body = String::from_utf8_lossy(&buffer[split + 4..split + 4 + len]).to_string();
        buffer.drain(..split + 4 + len);
        reqs.lock().push(Req { head, body });
        std::thread::sleep(delay);
        let response = format!("HTTP/1.1 {status} X\r\nContent-Length: 0\r\n\r\n");
        if connection.write_all(response.as_bytes()).is_err() {
            return;
        }
    }
}

fn content_length(head: &str) -> usize {
    head.lines()
        .find_map(|header_line| header_line.to_lowercase().strip_prefix("content-length:").map(|length| length.trim().parse::<usize>().unwrap_or(0)))
        .unwrap_or(0)
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// Polls `cond` for up to 10 s.
pub fn wait_for(what: &str, cond: impl Fn() -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !cond() {
        assert!(std::time::Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}
