//! The resyncer of a node: which resyncs it registers and cancels, what it keeps in memory for
//! them, what it writes to the resync file of a bucket, and what it counts while a resync runs.
use super::*;
use crate::*;
use crate::bucket_replication::bucket_config_doubles_tests::{BucketConfigs, with_bucket_configs};
use crate::bucket_replication::object_doubles_tests::SourceObjects;
use crate::bucket_replication::target_workflow_tests::{ARN, OBJECT, app_with_events};
use crate::domain::kernel::pathx;
use crate::internal::bucket::replication;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::Arc;
/// The start of a resync that the node has not tracked yet: what it reads from the drive of the
/// bucket first, what it records before any version is copied, and what it refuses when the drive
/// cannot be read.
use crate::bucket_replication::resync_replication::read_resync_meta;

#[path = "resyncer_status_tests/resyncer_status_runs.rs"]
mod resyncer_status_runs;
#[path = "resyncer_status_tests/resyncer_status_registration.rs"]
mod resyncer_status_registration;
use resyncer_status_runs::{BUCKET, OTHER_ARN, RESET, config_for, opts, resync_file, resyncer, seed, seed_one, seed_stamps, stamp, state_of, writes_of};
pub(super) use resyncer_status_runs::{with_resync_metrics};
