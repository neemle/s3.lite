use super::*;
use crate::cfg_common::to_xml;
use crate::cfg_digest::RawBody;
use crate::ctx::Prepared;
use crate::doubles_tests::{
    ScriptMetadata, ScriptNotifier, ScriptPolicy, ScriptedObjects, archive_cleanup_queue, headers,
    request_with_notifier,
};
use crate::s3::Adapter;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use bytes::Bytes;
use http::Method;
use md5::{Digest as _, Md5};
use s3lite_ctx::Ctx;
use s3lite_services::cmd::{Jentry, new_tier_config_mgr};
use s3lite_services::internal::bucket::{lifecycle, object::lock::Retention, versioning::Versioning};
use s3lite_services::internal::event;
use s3lite_services::pkg::policy;
use s3lite_types::cmd::{BucketNotFound, ObjectNotFound, VersionNotFound};
use s3s::dto::ObjectIdentifier;
use s3s::{S3, S3ErrorCode};

mod delete_documents;
mod delete_idempotent_and_remote;
mod delete_replication_and_tiers;
mod delete_suspended_and_locked;
use delete_documents::*;
use delete_replication_and_tiers::*;
