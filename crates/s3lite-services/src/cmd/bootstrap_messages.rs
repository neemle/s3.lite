//! PORT OF go-src/cmd/bootstrap-messages.go (67 lines)
#![warn(unused_must_use)]
use crate::admin_types;
use s3lite_ctx::Ctx;
use crate::internal::pubsub;

pub(crate) const BOOTSTRAP_TRACE_LIMIT: usize = 4 << 10;

#[derive(Default)]
pub struct BootstrapTracer {
    pub mu: parking_lot::RwLock<()>,
    pub info: parking_lot::RwLock<Vec<admin_types::TraceInfo>>,
}


impl BootstrapTracer {
    pub fn record(&self, info: admin_types::TraceInfo) {
        let _guard = self.mu.write();
        let mut recorded = self.info.write();

        if recorded.len() > BOOTSTRAP_TRACE_LIMIT {
            return;
        }
        recorded.push(info);
    }

    pub fn events(&self) -> Vec<admin_types::TraceInfo> {
        let mut trace_info: Vec<admin_types::TraceInfo> = Vec::with_capacity(BOOTSTRAP_TRACE_LIMIT);

        let _guard = self.mu.read();
        trace_info.extend(self.info.read().iter().cloned());

        trace_info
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
