//! One version to one target: what a replication sends, what it refuses to send, and what it records about the attempt.
use super::*;
use crate::bucket_replication::object_doubles_tests::{with_replication_state, SourceObjects};
use crate::bucket_replication::target_workflow_tests::{app_with_events, remote, remote_down, reply, ARN, OBJECT, TARGET_PATH, VERSION};
use crate::internal::bucket::replication;
use crate::internal::event;
use crate::{ObjectInfo, ObjectLayer, ReplicateObjectInfo, TargetClient};
use http::{Method, StatusCode};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_types::reloc::misc::COMPRESSION_ALGORITHM_V2;
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX;
use std::sync::Arc;

mod task_uploads;
mod task_preconditions_and_ssec;
mod task_large_objects;
use task_uploads::{BODY, ENCRYPTED, SOURCE, accepted, heal, mark_offline, replica_head, send, source_object, stored, task};
