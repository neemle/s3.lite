//! The replication state bookkeeping: statuses of the targets of an object version, the decision strings and the resync
//! status of a bucket.
use super::*;
use crate::*;
use crate::cmd::{REPLICATE_ALL, REPLICATE_METADATA, REPLICATE_NONE, target_reset_header};
use crate::internal::bucket::replication;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;

mod utils_statuses;
mod utils_resync_markers;
