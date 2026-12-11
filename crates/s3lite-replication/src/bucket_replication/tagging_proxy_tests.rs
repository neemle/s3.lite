//! The tagging of a version this node does not have: which replicas may be asked for it, what their answer means,
//! and what the authorization of the caller does to the answer.
use super::*;
use crate::*;
use crate::bucket_replication::bucket_config_doubles_tests::{BucketConfigs, with_bucket_configs};
use crate::bucket_replication::object_doubles_tests::with_replication_state;
use crate::bucket_replication::target_workflow_tests::{ARN, OBJECT, TARGET_PATH, VERSION, planned, planned_at, remote, reply};
use crate::internal::logger::{ReqInfo, request_info, set_req_info};
use crate::pkg::policy;
use crate::prelude::*;
use crate::s3_client::pkg::tags;
use crate::{AppState, AuthCtx, BucketPolicyQueries, ObjectOptions, PolicySysHandle, ReqHead};
use http::{HeaderMap, Method, StatusCode, Uri};
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::roundtrip::ReqBody;
use std::sync::Arc;

mod tagging_proxy_reads;
mod tagging_proxy_refusals;
use tagging_proxy_reads::{ALLOW_OBJECT_ONLY, ALLOW_TAGGING, OTHER, SOURCE, bucket_targets, caller, new_tags, node, options, registered, tags_reply};
