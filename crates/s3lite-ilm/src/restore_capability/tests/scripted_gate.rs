use s3lite_ctx::Ctx;
use crate::cmd::{RestoreCapabilityGate, RestoreCapabilityPeer};
use std::sync::Arc;
use anyhow::Result;

/// A gate and the servers it is asked about.
pub(super) struct ScriptedGate {
    pub(super) gate: RestoreCapabilityGate,
    pub(super) peers: Vec<Arc<dyn RestoreCapabilityPeer>>,
}

impl ScriptedGate {
pub(super) async fn check(&self, ctx: &Ctx) -> Result<()> {
        self.gate.check(self.peers.clone(), ctx).await
    }
}
