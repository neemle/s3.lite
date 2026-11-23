use s3lite_services::cmd::{
    ErasureServerPools, PoolRebalanceControl, PoolRebalanceRunner, RebalSaveOpts, RebalStatus,
    RebalanceMeta, RebalanceStats,
};
use crate::fixture::{
    BUCKET, Cluster, DRIVES, V1, V2, V3, committed_in, delete_v1_from_first_pool,
    expire_noncurrent_after_a_day, once, once_when, payload,
};
use crate::warm::{register_tier, transition_in};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{ObjectOptions, ObjectRef, PartRef, ReadRequest, UploadRef};
use s3lite_services::admin_types::{TRACE_REBALANCE, TraceInfo};
use s3lite_types::cmd::CompletePart;
use s3lite_testkit::drive_faults::{DriveHook, Op, Rule};
use s3lite_testkit::services_server::reader_of;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// The trace events of the rebalance that arrive until the guard is canceled.
pub(super) struct Trace {
    pub(super) events: tokio::sync::mpsc::Receiver<TraceInfo>,
    pub(super) stop: tokio_util::sync::CancellationToken,
}

impl Trace {
pub(super) fn collect(&mut self) -> Vec<TraceInfo> {
        self.stop.cancel();
        let mut seen = Vec::new();
        while let Ok(event) = self.events.try_recv() {
            seen.push(event);
        }
        seen
    }
}
