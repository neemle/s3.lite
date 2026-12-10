use super::*;
use crate::s3::Adapter;
use s3s::S3 as _;
use crate::doubles_tests::{ScriptMetadata, ScriptPolicy, ScriptedObjects, headers, request_with_metadata};
use s3lite_services::internal::bucket::object::lock as objectlock;
use s3lite_services::internal::bucket::replication;
use s3lite_types::cmd::BucketInfo;
use s3s::S3ErrorCode;
use std::sync::Arc;

mod versioning_exclusions;
mod versioning_suspension;
use versioning_exclusions::*;
