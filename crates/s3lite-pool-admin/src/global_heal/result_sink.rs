use crate::*;
use s3lite_admin_types as admin_types;
use std::sync::Arc;
use s3lite_ctx::Ctx;
use tokio::sync::mpsc;

// Hands the results of the heal entries to the collector of the tracker updates.
#[derive(Clone)]
pub struct ResultSink {
    pub(super) ctx: Ctx,
    pub(super) results: mpsc::Sender<HealEntryResult>,
    pub(super) sequence: Arc<HealSequence>,
}

impl ResultSink {
// Whether the result was handed over: false once the healing is canceled.
    pub(super) async fn send(&self, result: HealEntryResult) -> bool {
        tokio::select! {
            _ = self.ctx.cancelled() => {
                if !context_canceled(&self.ctx) {
                    healing_log_if(&self.ctx, self.ctx.err().map(anyhow::Error::from).as_ref(), &[]);
                }
                false
            }
            _ = self.results.send(result) => {
                self.sequence.count_scanned(admin_types::HEAL_ITEM_OBJECT);
                true
            }
        }
    }
}
