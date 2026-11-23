use s3lite_services::cmd::{BUCKET_LIFECYCLE_CONFIG, ErasureServerPools, PoolDecommissionControl, PoolDecommissionInfo};
use crate::fixture::{BUCKET, Cluster, DRIVES, V1, V2, V3, delete_of, expire_noncurrent_after_a_day};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{ObjectOptions, ObjectRef};
use s3lite_testkit::drive_faults::{DriveHook, Op, Rule};
use s3lite_testkit::services_server::reader_of;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

pub(super) const DAY: u64 = 24 * 3600;
