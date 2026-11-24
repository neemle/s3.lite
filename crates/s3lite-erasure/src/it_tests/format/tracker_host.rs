use crate::it_tests::common::*;

/// A host that records the healing trackers it was asked to store.
pub(super) struct TrackerHost(pub(super) std::sync::Mutex<Vec<String>>);

#[async_trait::async_trait]
impl crate::env::EngineHost for TrackerHost {
    fn sys_dirs(&self) -> s3lite_kernel::domain::kernel::sysdirs::SysDirs {
        sys()
    }
    async fn save_healing_tracker(&self, _ctx: &s3lite_ctx::Ctx, tracker: &mut s3lite_ports::cmd::HealingTracker) -> anyhow::Result<()> {
        self.0.lock().unwrap().push(tracker.heal_id.clone());
        Ok(())
    }
}
