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

pub(super) const STARTED: RebalStatus = RebalStatus(1);

pub(super) const COMPLETED: RebalStatus = RebalStatus(2);

pub(super) const STOPPED: RebalStatus = RebalStatus(3);

pub(super) const DAY: u64 = 24 * 3600;
