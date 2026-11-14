//! PORT OF go-src/cmd/bootstrap-messages.go (67 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use once_cell::sync::Lazy;
use crate::madmin;
use crate::vendor::context::Context;
use crate::internal::pubsub;

pub const bootstrapTraceLimit: usize = 4 << 10;

#[derive(Default)]
pub struct bootstrapTracer {
    pub mu: parking_lot::RwLock<()>,
    pub info: parking_lot::RwLock<Vec<madmin::TraceInfo>>,
}

pub static globalBootstrapTracer: Lazy<bootstrapTracer> = Lazy::new(|| bootstrapTracer::default());

impl bootstrapTracer {
    pub fn Record(&self, info: madmin::TraceInfo) {
        let _g = self.mu.write();
        let mut bsInfo = self.info.write();

        if bsInfo.len() > bootstrapTraceLimit {
            return;
        }
        bsInfo.push(info);
    }

    pub fn Events(&self) -> Vec<madmin::TraceInfo> {
        let mut traceInfo: Vec<madmin::TraceInfo> = Vec::with_capacity(bootstrapTraceLimit);

        let _g = self.mu.read();
        traceInfo.extend(self.info.read().iter().cloned());

        traceInfo
    }

    pub fn Publish(&self, ctx: &Context, trace: &pubsub::PubSub<madmin::TraceInfo, madmin::TraceType>) {
        for bsEvent in self.Events() {
            if bsEvent.Message != "" {
                // select { case <-ctx.Done(): default: trace.Publish(bsEvent) }
                if ctx.Err().is_some() {
                } else {
                    trace.Publish(bsEvent);
                }
            }
        }
    }
}
