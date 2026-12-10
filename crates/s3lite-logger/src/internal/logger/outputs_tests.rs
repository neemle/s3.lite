use super::target::loggertypes::{TARGET_CONSOLE, TARGET_HTTP, TARGET_KAFKA, TargetStats, TargetType};
use super::*;
use crate::admin_types::logger::{audit as audit_types, log};
use anyhow::{Result, anyhow};
use parking_lot::{Mutex, MutexGuard};
use std::any::Any;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

mod sink_registration_and_log_once;

struct RecordingSink {
    name: &'static str,
    kind: TargetType,
    initializing_fails: AtomicBool,
    delivery_fails: bool,
    initializations: AtomicUsize,
    cancelled: Option<std::sync::mpsc::Sender<&'static str>>,
    logs: Mutex<Vec<log::Entry>>,
    audits: Mutex<Vec<audit_types::Entry>>,
}

impl RecordingSink {
    fn new(name: &'static str, kind: TargetType) -> Self {
        Self {
            name,
            kind,
            initializing_fails: AtomicBool::new(false),
            delivery_fails: false,
            initializations: AtomicUsize::new(0),
            cancelled: None,
            logs: Mutex::new(Vec::new()),
            audits: Mutex::new(Vec::new()),
        }
    }
}

#[async_trait::async_trait]
impl Target for RecordingSink {
    fn string(&self) -> String {
        self.name.to_owned()
    }

    fn endpoint(&self) -> String {
        self.name.to_owned()
    }

    fn stats(&self) -> TargetStats {
        TargetStats {
            total_messages: (self.logs.lock().len() + self.audits.lock().len()) as i64,
            ..Default::default()
        }
    }

    async fn initialize(&self, _ctx: &Ctx) -> Result<()> {
        self.initializations.fetch_add(1, Ordering::Relaxed);
        if self.initializing_fails.load(Ordering::Relaxed) {
            return Err(anyhow!("receiver could not initialize"));
        }
        Ok(())
    }

    fn is_online(&self, _ctx: &Ctx) -> bool {
        !self.initializing_fails.load(Ordering::Relaxed)
    }

    fn cancel(&self) {
        if let Some(cancelled) = &self.cancelled {
            cancelled.send(self.name).unwrap();
        }
    }

    fn deliver_entry(&self, _ctx: &Ctx, entry: &dyn Any) -> Result<()> {
        if self.delivery_fails {
            return Err(anyhow!("receiver unavailable"));
        }
        if let Some(entry) = entry.downcast_ref::<log::Entry>() {
            self.logs.lock().push(entry.clone());
        } else {
            self.audits
                .lock()
                .push(entry.downcast_ref::<audit_types::Entry>().unwrap().clone());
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

struct TestTargets {
    _serial: MutexGuard<'static, ()>,
    system_targets: Vec<Arc<dyn Target>>,
    audit_targets: Vec<Arc<dyn Target>>,
    console: Option<Arc<dyn Target>>,
    old_log_once: HashMap<String, String>,
    flags: [bool; 2],
}

impl TestTargets {
    fn empty() -> Self {
        let serial = TEST_LOGGER_GLOBALS.lock();
        let system_targets = std::mem::take(&mut *SYSTEM_TARGETS.mu.write());
        let audit_targets = std::mem::take(&mut *AUDIT_TARGETS.mu.write());
        let console = CONSOLE_TGT.write().take();
        let old_log_once = std::mem::take(&mut *LOG_ONCE.id_map.lock());
        let flags = [&DISABLE_LOG, &ANON_FLAG].map(|flag| flag.swap(false, Ordering::SeqCst));
        Self {
            _serial: serial,
            system_targets,
            audit_targets,
            console,
            old_log_once,
            flags,
        }
    }
}

impl Drop for TestTargets {
    fn drop(&mut self) {
        SYSTEM_TARGETS.set(std::mem::take(&mut self.system_targets));
        AUDIT_TARGETS.set(std::mem::take(&mut self.audit_targets));
        *CONSOLE_TGT.write() = self.console.take();
        *LOG_ONCE.id_map.lock() = std::mem::take(&mut self.old_log_once);
        for (flag, value) in [&DISABLE_LOG, &ANON_FLAG].into_iter().zip(self.flags) {
            flag.store(value, Ordering::SeqCst);
        }
    }
}

fn message_of(entry: &log::Entry) -> &str {
    entry.trace.as_ref().map_or(&entry.message, |trace| &trace.message)
}
