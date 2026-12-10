//! The test doubles of this crate: an object layer that answers from a script and records what it was asked, so the
//! body of a handler can be driven by a unit test without a server, a disk or a network. The file name ends in
//! `_tests.rs`, which is the rule the coverage run uses to leave test code out of the numbers.
#![allow(clippy::too_many_arguments, unused_variables)]

use anyhow::{Error, Result, anyhow};
use async_trait::async_trait;
use parking_lot::Mutex;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::dynamic_timeouts::DynamicTimeout;
use s3lite_kernel::domain::kernel::miscutil::ItemOrErr;
use s3lite_ports::cmd::engine_vocab::RestoreRequestStatus;
use s3lite_ports::cmd::object_api_interface::{BucketOptions, DeleteBucketOptions, MakeBucketOptions, ObjectOptions, WalkOptions};
use s3lite_ports::ports::locking::RWLocker;
use s3lite_ports::ports::object::{
    BucketPrefix, CopyPartSpec, CopySpec, ListObjectsArgs, ListObjectsV2Args, ListUploadsArgs, ListVersionsArgs, ObjectLayer, ObjectRef, PartRef,
    PartsPage, ReadRequest, UploadRef,
};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_services::s3_client::pkg::tags;
use s3lite_http::internal::http::ConnMeta;
use s3lite_services::admin_types;
use s3lite_services::cmd::{
    AppState, BucketConfigChange, BucketConfigDocuments, BucketConfigRules, BucketConfigUpdates, BucketMetadata, BucketMetadataHandle,
    BucketMetadataRegistry, BucketMetadataRefresh, BucketMetadataStore, BucketMetadataUpdate, BucketObjectLockHandle, BucketObjectLockQueries,
    BucketPolicyQueries, BucketReplicationSources, BucketVersioningHandle, BucketVersioningQueries, ConfigError, EventArgs, EventNotifierHandle, ExpiryOpMsg,
    ExpiryState, ExpiryStats, HubAny, IlmSlots, NotificationRules, NotificationTargets, PolicySysHandle, new_lifecycle_sys_over, new_tier_config_mgr,
};
use s3lite_services::internal::bucket::{cors, encryption, lifecycle, replication, versioning};
use s3lite_services::internal::bucket::object::lock as objectlock;
use s3lite_services::internal::config::dns;
use s3lite_services::internal::event;
use s3lite_time::Timestamp;
use s3lite_types::cmd::{
    BucketExists, BucketNotEmpty, BucketObjectLockConfigNotFound, BucketReplicationConfigNotFound,
    HTTPRangeSpecMethods, ObjectNotFound, PreConditionFailed,
};
use s3lite_services::pkg::policy;
use s3s::S3Request;
use s3lite_types::cmd::{
    BucketInfo, CompletePart, DataUsageInfo, FileInfo, ListMultipartsInfo, ListObjectVersionsInfo, ListObjectsInfo, ListObjectsV2Info, ListPartsInfo,
    MultipartInfo, NewMultipartUploadResult, ObjectInfo, PartInfo, StorageInfo,
};
use s3lite_types::reloc::usage::{DeletedObject, ObjectToDelete};
use s3lite_types::reloc::erasure::{CopyObjectPlan, HealObjectFn, HealthOptions, HealthResult, ObjectLockRequest};
use s3lite_types::reloc::locking::LockContext;
use s3lite_types::reloc::readers::{GetObjectReader, PutObjReader};
use std::sync::Arc;

mod locks_and_dns;
mod scripted_objects;
mod object_layer;
mod scripted_policy;
mod scripted_metadata;
mod scripted_notifier_and_requests;
pub(crate) use locks_and_dns::*;
pub(crate) use scripted_objects::*;
pub(crate) use scripted_policy::*;
pub(crate) use scripted_metadata::*;
pub(crate) use scripted_notifier_and_requests::*;
