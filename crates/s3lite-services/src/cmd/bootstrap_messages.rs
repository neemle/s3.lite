//! PORT OF go-src/cmd/bootstrap-messages.go (67 lines)
#![warn(unused_must_use)]
use crate::admin_types;
use s3lite_ctx::Ctx;
use crate::internal::pubsub;

pub const BOOTSTRAP_TRACE_LIMIT: usize = 4 << 10;

/// The trace events of the start of the node, kept until a trace subscriber asks for them.
#[derive(Default)]
pub struct BootstrapTracer {
    recorded: parking_lot::RwLock<Vec<admin_types::TraceInfo>>,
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
