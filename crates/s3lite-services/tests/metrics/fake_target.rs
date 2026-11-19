//! A log target with the numbers a test sets: what the logger targets of a node report to the metrics. The targets are
//! process wide and the start of a node applies its configuration to them, so a test that installs some starts its node
//! alone and keeps it that way until it is done.
use s3lite_ctx::Ctx;
use s3lite_logger::internal::logger::target::loggertypes::{TARGET_HTTP, TARGET_KAFKA, TargetStats, TargetType};
use s3lite_logger::internal::logger::{AUDIT_TARGETS, LogSink, SYSTEM_TARGETS};
use crate::support::{TestServer, named};
use std::sync::Arc;
use tokio::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};

static STARTS: RwLock<()> = RwLock::const_new(());

/// Held while a node starts: no test that installs log targets runs meanwhile.
pub async fn starting() -> RwLockReadGuard<'static, ()> {
    STARTS.read().await
}

/// A node that starts alone and has the given log targets; they stay while the guard lives.
pub async fn node_with_targets(tag: &str, system: Vec<Arc<FakeTarget>>, audit: Vec<Arc<FakeTarget>>) -> (TestServer, RwLockWriteGuard<'static, ()>) {
    let alone = STARTS.write().await;
    let server = named(TestServer::start(tag).await);
    install(system, audit);
    (server, alone)
}

pub fn install(system: Vec<Arc<FakeTarget>>, audit: Vec<Arc<FakeTarget>>) {
    SYSTEM_TARGETS.set(system.into_iter().map(|target| target as Arc<dyn LogSink>).collect());
    AUDIT_TARGETS.set(audit.into_iter().map(|target| target as Arc<dyn LogSink>).collect());
}

pub struct FakeTarget {
    name: String,
    kind: TargetType,
    stats: TargetStats,
    online: bool,
}

impl FakeTarget {
    pub fn http(name: &str, queued: isize, total: i64, failed: i64, online: bool) -> Arc<FakeTarget> {
        Arc::new(FakeTarget { name: name.to_string(), kind: TARGET_HTTP, stats: TargetStats { queue_length: queued, total_messages: total, failed_messages: failed }, online })
    }

    pub fn kafka(name: &str, queued: isize, total: i64, failed: i64) -> Arc<FakeTarget> {
        Arc::new(FakeTarget { name: name.to_string(), kind: TARGET_KAFKA, stats: TargetStats { queue_length: queued, total_messages: total, failed_messages: failed }, online: true })
    }
}

#[async_trait::async_trait]
impl LogSink for FakeTarget {
    fn string(&self) -> String {
        self.name.clone()
    }

    fn endpoint(&self) -> String {
        format!("http://{}.example.com/log", self.name)
    }

    fn stats(&self) -> TargetStats {
        self.stats.clone()
    }

    async fn initialize(&self, _ctx: &Ctx) -> anyhow::Result<()> {
        Ok(())
    }

    fn is_online(&self, _ctx: &Ctx) -> bool {
        self.online
    }

    fn cancel(&self) {}

    fn deliver_entry(&self, _ctx: &Ctx, _entry: &dyn std::any::Any) -> anyhow::Result<()> {
        Ok(())
    }

    fn type_(&self) -> TargetType {
        self.kind
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}
