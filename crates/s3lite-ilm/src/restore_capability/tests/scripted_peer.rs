use s3lite_ctx::Ctx;
use async_trait::async_trait;
use crate::cmd::{NATIVE_RESTORE_CAPABILITY, RestoreCapabilityPeer};
use anyhow::{Result, anyhow};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// A server of the cluster that the test scripts: its connection, its answer and what happens while it is asked.
pub(super) struct ScriptedPeer {
    pub(super) name: String,
    pub(super) connection: parking_lot::Mutex<(String, bool)>,
    pub(super) answer: parking_lot::Mutex<Option<String>>,
    pub(super) asked: AtomicUsize,
    pub(super) hangs: AtomicBool,
    pub(super) on_ask: Option<Box<dyn Fn(&ScriptedPeer) + Send + Sync>>,
    pub(super) on_connection_read: Option<Box<dyn Fn() + Send + Sync>>,
}

impl ScriptedPeer {
pub(super) fn answering(name: &str, answer: Option<&str>) -> ScriptedPeer {
        ScriptedPeer {
            name: name.to_string(),
            connection: parking_lot::Mutex::new(("connection-1".to_string(), true)),
            answer: parking_lot::Mutex::new(answer.map(ToString::to_string)),
            asked: AtomicUsize::new(0),
            hangs: AtomicBool::new(false),
            on_ask: None,
            on_connection_read: None,
        }
    }

pub(super) fn supporting(name: &str) -> ScriptedPeer {
        ScriptedPeer::answering(name, Some(NATIVE_RESTORE_CAPABILITY))
    }

pub(super) fn reconnect(&self) {
        self.connection.lock().0 = "connection-2".to_string();
    }
}

#[async_trait]
impl RestoreCapabilityPeer for ScriptedPeer {
    fn restore_server(&self) -> String {
        self.name.clone()
    }

    fn restore_connection(&self) -> (String, bool) {
        if let Some(hook) = &self.on_connection_read {
            hook();
        }
        self.connection.lock().clone()
    }

    async fn restore_capability(&self, ctx: &Ctx) -> Result<String> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        if let Some(hook) = &self.on_ask {
            hook(self);
        }
        if self.hangs.load(Ordering::SeqCst) {
            ctx.cancelled().await;
            return Err(anyhow!("the question was cancelled"));
        }
        self.answer.lock().clone().ok_or_else(|| anyhow!("unknown question"))
    }
}
