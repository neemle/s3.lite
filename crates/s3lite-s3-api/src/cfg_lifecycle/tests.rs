use super::*;
use crate::cfg_digest::RawBody;
use crate::ctx::Prepared;
use crate::doubles_tests::{ScriptMetadata, ScriptPolicy, ScriptedObjects, headers, request_with_metadata};
use crate::s3::Adapter;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use bytes::Bytes;
use md5::{Digest as _, Md5};
use s3lite_services::cmd::new_tier_config_mgr;
use s3lite_services::internal::bucket::object::lock::Retention;
use s3lite_types::cmd::BucketInfo;
use s3s::S3 as _;
use std::sync::Arc;

mod lifecycle_rejections;
mod lifecycle_documents;
use lifecycle_rejections::*;
