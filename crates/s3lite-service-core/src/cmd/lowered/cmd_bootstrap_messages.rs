//! Items lowered out of `cmd/bootstrap_messages` so that the crates form a DAG (services split, phase A).

use s3lite_admin_types as admin_types;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::pubsub;

pub const BOOTSTRAP_TRACE_LIMIT: usize = 4 << 10;

/// The trace events of the start of the node, kept until a trace subscriber asks for them.
#[derive(Default)]
pub struct BootstrapTracer {
    pub recorded: parking_lot::RwLock<Vec<admin_types::TraceInfo>>,
}

impl BootstrapTracer {
    pub fn record(&self, info: admin_types::TraceInfo) {
        let mut recorded = self.recorded.write();
        if recorded.len() > BOOTSTRAP_TRACE_LIMIT {
            return;
        }
        recorded.push(info);
    }

    pub fn events(&self) -> Vec<admin_types::TraceInfo> {
        self.recorded.read().clone()
    }

    pub fn publish(&self, ctx: &Ctx, trace: &pubsub::PubSub<admin_types::TraceInfo, admin_types::TraceType>) {
        for event in self.events().into_iter().filter(|event| !event.message.is_empty()) {
            // select { case <-ctx.Done(): default: trace.Publish(bsEvent) }
            if ctx.err().is_none() {
                trace.publish(event);
            }
        }
    }
}
