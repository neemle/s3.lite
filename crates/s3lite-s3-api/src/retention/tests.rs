use super::*;
use crate::cfg_digest::RawBody;
use crate::doubles_tests::{
    ScriptMetadata, ScriptNotifier, ScriptPolicy, ScriptedObjects, headers, request_with_notifier,
};
use crate::s3::Adapter;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use bytes::Bytes;
use http::{HeaderMap, Method};
use md5::{Digest, Md5};
use s3lite_services::cmd::{AuthCtx, new_iam_handle};
use s3lite_services::internal::bucket::versioning::Versioning;
use s3lite_services::internal::logger;
use s3lite_time::Timestamp;
use s3lite_types::cmd::BucketInfo;
use s3lite_types::reloc::replication::OBJECT_LOCK_LEGAL_HOLD_TIMESTAMP;
use s3s::S3;
use s3s::dto::{GetObjectLegalHoldInput, ObjectLockLegalHold, ObjectLockLegalHoldStatus, PutObjectLegalHoldInput};
use std::collections::HashMap;

mod retention_documents;
mod retention_reads_and_versions;
mod legal_hold_and_extension;
use retention_documents::*;
