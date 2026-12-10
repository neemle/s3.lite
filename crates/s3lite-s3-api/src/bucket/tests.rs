use super::*;
use crate::ctx::Prepared;
use crate::doubles_tests::{
    ScriptMetadata, ScriptNotifier, ScriptPolicy, ScriptedObjects, headers, request_with_notifier,
};
use crate::s3::Adapter;
use http::Method;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::engine_vocab::NO_OP;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_services::admin_types::ReplicationMRF;
use s3lite_services::cmd::{HubAny, NoPeers, ReplicationBacklog, ReplicationResync, ReplicationWorkers, ResyncOpts};
use s3lite_services::internal::bucket::versioning::Versioning;
use s3lite_types::cmd::BucketInfo;
use s3s::dto::CreateBucketConfiguration;
use s3s::{S3, S3ErrorCode};
use std::sync::Arc;

mod bucket_creation;
mod bucket_region_and_delete;
use bucket_creation::*;
