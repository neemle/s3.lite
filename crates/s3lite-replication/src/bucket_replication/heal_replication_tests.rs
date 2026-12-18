//! The healing of one version: the resync status a node keeps for a bucket, and the task the heal
//! of a version hands to the pool of workers.
use super::*;
use crate::admin_types;
use crate::bucket_replication::bucket_config_doubles_tests::{BucketConfigs, with_bucket_configs};
use crate::bucket_replication::object_doubles_tests::{SourceObjects, with_replication_state};
use crate::bucket_replication::pool_sizing::PoolSizing;
use crate::bucket_replication::resync_replication::pending_resync_status;
use crate::bucket_replication::target_workflow_tests::{ARN, OBJECT, VERSION, app_with_events, planned};
use crate::domain::kernel::pathx;
use crate::internal::bucket::replication;
use crate::internal::http as xhttp;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::sync::Arc;

#[path = "heal_replication_tests/heal_replication_resync_status.rs"]
mod heal_replication_resync_status;
#[path = "heal_replication_tests/heal_replication_decisions.rs"]
mod heal_replication_decisions;
#[path = "heal_replication_tests/heal_replication_existing_off.rs"]
mod heal_replication_existing_off;
use heal_replication_resync_status::{BUCKET, RESET, VEEAM_REPORTS, after, disabled_rule, heal, heal_with, held, resynced, rule, stamp, version};
