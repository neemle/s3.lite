//! The read of an object from a replication target: the head that finds the version this node does not have,
//! the targets that may be read at all, and the body that follows the head.
use super::*;
use crate::*;
use crate::bucket_replication::bucket_config_doubles_tests::{BucketConfigs, with_bucket_configs};
use crate::bucket_replication::object_doubles_tests::with_replication_state;
use crate::bucket_replication::target_workflow_tests::{ARN, OBJECT, TARGET_PATH, VERSION, planned, remote, reply};
use crate::internal::bucket::replication;
use crate::prelude::*;
use crate::s3_client as s3c;
use http::{HeaderMap, Method, Response, StatusCode};
use s3lite_kernel::domain::kernel::roundtrip::ReqBody;
use s3lite_ctx::Ctx;
use tokio::io::AsyncReadExt;

mod proxy_read_heads;
mod proxy_read_ranges;
use proxy_read_heads::{head_reply, one_target, request, target_registry};
