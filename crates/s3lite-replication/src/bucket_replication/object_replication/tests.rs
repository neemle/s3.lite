use super::*;
/// One version to all the targets of its bucket: what the source records about the attempt, and
/// what it does when the config, the lock, the target or its own metadata write refuses.
use crate::bucket_replication::bucket_config_doubles_tests::{BucketConfigs, with_bucket_configs};
use crate::bucket_replication::object_doubles_tests::{SourceObjects, with_replication_state};
use crate::bucket_replication::constants::REPLICATE_NONE;
use crate::bucket_replication::pool_sizing::PoolSizing;
use crate::bucket_replication::replication_pool::ReplicationPool;
use crate::bucket_replication::target_workflow_tests::{app_with_events, planned, reply, Notices, Wire, ARN, OBJECT, VERSION};
use http::{Method, Response, StatusCode};
use s3lite_kernel::domain::kernel::roundtrip::ReqBody;
use s3lite_time::Timestamp;
use std::collections::HashMap;

mod object_replication_sends;
mod object_replication_failures;
use object_replication_sends::{BUCKET, OTHER, accepted, config_to, node_at, node_with, refused, replicate};
