use crate::ctx::Prepared;
use crate::doubles_tests::{
    ScriptMetadata, ScriptNotifier, ScriptPolicy, ScriptedObjects, StoredObject, headers, request_with_notifier,
};
use crate::{front, stack};
use axum::body::Body;
use http::{Method, StatusCode};
use md5::{Digest, Md5};
use s3lite_services::cmd::{AppState, decrypt_object_meta_with, new_bucket_sse_config_sys, new_tier_config_mgr};
use s3lite_services::internal::bucket::versioning::Versioning;
use s3lite_services::internal::crypto::Type as _;
use s3lite_services::internal::{crypto, event, hash, http as xhttp, kms};
use s3lite_services::pkg::policy;
use s3lite_services::sio;
use s3lite_time::Timestamp;
use s3lite_types::cmd::{ObjectInfo, PartInfo};
use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::sync::Arc;
use tower::ServiceExt;

mod source_streaming;
mod key_onto_itself;
mod compression_and_directives;
mod source_changes_and_checksums;
use source_streaming::*;
use source_changes_and_checksums::*;
