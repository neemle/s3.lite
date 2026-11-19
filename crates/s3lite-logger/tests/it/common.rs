//! Shared fixtures: the global gate, an in-memory log sink with fault injection and an output capture.
use anyhow::Result;
use parking_lot::{Mutex, MutexGuard};
use s3lite_ctx::Ctx;
use s3lite_logger::internal::logger::target::loggertypes::{TargetStats, TargetType, TARGET_CONSOLE, TARGET_HTTP};
use s3lite_logger::internal::logger::{self as logger, LogSink};
use s3lite_admin_types::logger::{audit, log};
use std::any::Any;
use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

static GATE: Mutex<()> = Mutex::new(());

/// Output capture shared with the logger's `Output` writer.
#[derive(Clone, Default)]
pub struct Capture(pub Arc<Mutex<Vec<u8>>>);

impl Capture {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock()).to_string()
    }
}

impl Write for Capture {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Holds the gate; dropping it restores the defaults for the next test.
pub struct Env {
    _gate: MutexGuard<'static, ()>,
    pub out: Capture,
    pub exits: Arc<Mutex<Vec<i32>>>,
}

fn reset() {
    use std::sync::atomic::Ordering::SeqCst;
    logger::DISABLE_LOG.store(false, SeqCst);
    logger::QUIET_FLAG.store(false, SeqCst);
    logger::JSON_FLAG.store(false, SeqCst);
    logger::ANON_FLAG.store(false, SeqCst);
    logger::SYSTEM_TARGETS.set(vec![]);
    logger::AUDIT_TARGETS.set(vec![]);
    *logger::CONSOLE_TGT.write() = None;
    logger::LOG_ONCE.id_map.lock().clear();
    logger::set_http_hooks(default_hooks());
}

fn default_hooks() -> logger::HttpHooks {
    logger::HttpHooks { deployment_id: std::sync::Arc::new(String::new), server_version: std::sync::Arc::new(String::new) }
}

pub fn env() -> Env {
    let gate = GATE.lock();
    reset();
    let out = Capture::default();
    *logger::OUTPUT.lock() = Box::new(out.clone());
    let exits = Arc::new(Mutex::new(Vec::new()));
    let e2 = exits.clone();
    *logger::EXIT_FUNC.write() = Arc::new(move |code| e2.lock().push(code));
    Env { _gate: gate, out, exits }
}

impl Drop for Env {
    fn drop(&mut self) {
        reset();
        *logger::OUTPUT.lock() = Box::new(std::io::sink());
        *logger::EXIT_FUNC.write() = Arc::new(|code| std::process::exit(code));
    }
}

pub fn ctx() -> Ctx {
    Ctx::background()
}

/// What a `MemSink` does when it is asked to send.
#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Ok,
    Fail,
    Panic,
}

/// A log target that records what it got.
pub struct MemSink {
    pub name: String,
    pub kind: TargetType,
    pub logs: Mutex<Vec<log::Entry>>,
    pub audits: Mutex<Vec<audit::Entry>>,
    pub mode: Mutex<Mode>,
    pub inits: AtomicUsize,
    pub cancels: AtomicUsize,
    pub init_fails: AtomicBool,
    pub init_panics: AtomicBool,
}

impl MemSink {
    pub fn new(name: &str, kind: TargetType) -> Arc<MemSink> {
        Arc::new(MemSink {
            name: name.to_string(),
            kind,
            logs: Mutex::new(Vec::new()),
            audits: Mutex::new(Vec::new()),
            mode: Mutex::new(Mode::Ok),
            inits: AtomicUsize::new(0),
            cancels: AtomicUsize::new(0),
            init_fails: AtomicBool::new(false),
            init_panics: AtomicBool::new(false),
        })
    }
    pub fn http(name: &str) -> Arc<MemSink> {
        MemSink::new(name, TARGET_HTTP)
    }
    pub fn console() -> Arc<MemSink> {
        MemSink::new("console", TARGET_CONSOLE)
    }
    pub fn set_mode(&self, mode: Mode) {
        *self.mode.lock() = mode;
    }
    pub fn messages(&self) -> Vec<String> {
        self.logs.lock().iter().map(|log| log.trace.as_ref().map(|trace| trace.message.clone()).unwrap_or_else(|| log.message.clone())).collect()
    }
}

#[async_trait::async_trait]
impl LogSink for MemSink {
    fn string(&self) -> String {
        self.name.clone()
    }
    fn endpoint(&self) -> String {
        format!("mem://{}", self.name)
    }
    fn stats(&self) -> TargetStats {
        TargetStats { queue_length: 0, total_messages: self.logs.lock().len() as i64, failed_messages: 0 }
    }
    async fn initialize(&self, _ctx: &Ctx) -> Result<()> {
        self.inits.fetch_add(1, Ordering::SeqCst);
        if self.init_panics.load(Ordering::SeqCst) {
            panic!("init exploded");
        }
        if self.init_fails.load(Ordering::SeqCst) {
            anyhow::bail!("cannot connect");
        }
        Ok(())
    }
    fn is_online(&self, _ctx: &Ctx) -> bool {
        true
    }
    fn cancel(&self) {
        self.cancels.fetch_add(1, Ordering::SeqCst);
    }
    fn deliver_entry(&self, _ctx: &Ctx, entry: &dyn Any) -> Result<()> {
        match *self.mode.lock() {
            Mode::Panic => panic!("sink {} exploded", self.name),
            Mode::Fail => anyhow::bail!("sink {} is down", self.name),
            Mode::Ok => {}
        }
        if let Some(downcast_ref) = entry.downcast_ref::<log::Entry>() {
            self.logs.lock().push(downcast_ref.clone());
        } else if let Some(downcast_ref) = entry.downcast_ref::<audit::Entry>() {
            self.audits.lock().push(downcast_ref.clone());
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

pub fn system(sinks: &[&Arc<MemSink>]) {
    logger::SYSTEM_TARGETS.set(sinks.iter().map(|sink| (*sink).clone() as Arc<dyn LogSink>).collect());
}

pub fn audit_targets(sinks: &[&Arc<MemSink>]) {
    logger::AUDIT_TARGETS.set(sinks.iter().map(|sink| (*sink).clone() as Arc<dyn LogSink>).collect());
}
