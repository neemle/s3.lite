//! The replication of one delete to the targets of its bucket: the delete that reaches the replica,
//! the marker the source no longer holds, and the replica that refuses.
use super::*;
use crate::bucket_replication::bucket_config_doubles_tests::{BucketConfigs, with_bucket_configs};
use crate::bucket_replication::delete_replication::DeleteReplication;
use crate::bucket_replication::object_doubles_tests::{SourceObjects, with_replication_state};
use crate::bucket_replication::pool_sizing::PoolSizing;
use crate::bucket_replication::target_workflow_tests::{ARN, OBJECT, VERSION, Notices, Wire, app_with_events, planned, reply};
use crate::internal::bucket::replication;
use crate::internal::event;
use crate::*;
use http::{Response, StatusCode};
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::roundtrip::ReqBody;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::sync::Arc;

#[path = "delete_replication_tests/delete_replication_decisions.rs"]
mod delete_replication_decisions;
#[path = "delete_replication_tests/delete_replication_targets.rs"]
mod delete_replication_targets;
use delete_replication_decisions::{BUCKET, decision, marker, replica_head, replicated_node};
