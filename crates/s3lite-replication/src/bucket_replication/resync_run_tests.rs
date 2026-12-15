//! The run of the resync of one target of a bucket: which listing it asks the object layer for, which
//! versions it hands to its workers, and what it leaves in the resync status of the bucket when it ends.
use crate::admin_types;
use crate::bucket_replication::bucket_config_doubles_tests::{BucketConfigs, with_bucket_configs};
use crate::bucket_replication::object_doubles_tests::{SourceObjects, with_replication_state};
use crate::bucket_replication::resyncer_status_tests::with_resync_metrics;
use crate::bucket_replication::pool_sizing::PoolSizing;
use crate::bucket_replication::replication_pool::ReplicationPool;
use crate::bucket_replication::constants::{RESYNC_PARALLEL_ROUTINES, RESYNC_WORKER_INBOX};
use crate::bucket_replication::resync_run::ResyncRun;
use crate::bucket_replication::target_workflow_tests::{ARN, app_with_events, planned, Wire};
use crate::internal::bucket::replication;
use crate::*;
use http::Response;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::roundtrip::ReqBody;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::sync::Arc;

#[path = "resync_run_tests/resync_run_configuration.rs"]
mod resync_run_configuration;
#[path = "resync_run_tests/resync_run_cancellation.rs"]
mod resync_run_cancellation;
use resync_run_configuration::{BUCKET, FIRST, RESET, SECOND, after, config_to, node, opts, target, version};
