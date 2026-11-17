//! PORT OF go-src/cmd/bootstrap-messages.go (67 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use std::sync::LazyLock;
use crate::admin_types;
use s3lite_ctx::Ctx;
use crate::internal::pubsub;

pub const bootstrapTraceLimit: usize = 4 << 10;

#[derive(Default)]
pub struct bootstrapTracer {
    pub mu: parking_lot::RwLock<()>,
    pub info: parking_lot::RwLock<Vec<admin_types::TraceInfo>>,
}


impl bootstrapTracer {
    pub fn Record(&self, info: admin_types::TraceInfo) {
        let _g = self.mu.write();
        let mut bsInfo = self.info.write();

        if bsInfo.len() > bootstrapTraceLimit {
            return;
        }
        bsInfo.push(info);
    }

    pub fn Events(&self) -> Vec<admin_types::TraceInfo> {
        let mut traceInfo: Vec<admin_types::TraceInfo> = Vec::with_capacity(bootstrapTraceLimit);

        let _g = self.mu.read();
        traceInfo.extend(self.info.read().iter().cloned());

        traceInfo
    }

    pub fn Publish(&self, ctx: &Ctx, trace: &pubsub::PubSub<admin_types::TraceInfo, admin_types::TraceType>) {
        for bsEvent in self.Events() {
            if !bsEvent.Message.is_empty() {
                // select { case <-ctx.Done(): default: trace.Publish(bsEvent) }
                if ctx.err().is_some() {
                } else {
                    trace.Publish(bsEvent);
                }
            }
        }
    }
}
