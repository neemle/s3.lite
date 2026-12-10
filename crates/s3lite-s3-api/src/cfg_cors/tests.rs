use super::*;
use crate::cfg_digest::RawBody;
use crate::ctx::Prepared;
use crate::doubles_tests::{
    ScriptMetadata, ScriptPolicy, ScriptedObjects, StoredObject, headers, request_with_metadata,
};
use crate::errors::from_code;
use crate::s3::Adapter;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use bytes::Bytes;
use http::{HeaderMap, Method};
use md5::{Digest as _, Md5};
use s3lite_services::cmd::{
    BUCKET_METADATA_FILE, BUCKET_METADATA_FORMAT, BUCKET_METADATA_VERSION, BucketMetadata, NoPeers,
};
use s3lite_time::Timestamp;
use s3lite_types::cmd::{BucketInfo, ObjectInfo};
use s3lite_types::reloc::misc::BUCKET_META_PREFIX;
use s3s::dto::CORSRule;
use s3s::{S3, S3ErrorCode};
use std::sync::Arc;

mod cors_documents;
mod cors_lock_release;
use cors_documents::*;
