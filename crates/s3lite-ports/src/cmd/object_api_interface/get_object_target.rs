use s3lite_time::Timestamp;
use crate::cmd::engine_vocab::{
    DeleteAllMatch, DeleteAllResult, ObjectLockState, ObjectMetaEncryptFn, ReplicaContentGuardFn,
    RestoreOwner, RestoreRequestStatus, SRBucketDeleteOp,
};
use crate::ports::storage::StorageAPI;
use s3lite_kernel::domain::kernel::miscutil::{ItemOrErr, utc_now};
use s3lite_types::cmd::{
    BucketInfo, CompletePart, FileInfo, HTTPRangeSpec, ListMultipartsInfo, ListObjectVersionsInfo,
    ListObjectsInfo, ListObjectsV2Info, ListPartsInfo, MultipartInfo, NewMultipartUploadResult,
    ObjectInfo, PartInfo, StorageInfo,
};
use s3lite_types::cmd::data_usage_utils::DataUsageInfo;
use s3lite_types::cmd::restore_attempt::RestoreAttempt;
use s3lite_types::reloc::erasure::{CopyObjectPlan, HealObjectFn, HealthOptions, HealthResult, ObjectLockRequest};
use s3lite_types::reloc::ilm::{LcAuditEvent, RestoreObjectRequest};
use s3lite_types::reloc::locking::LockContext;
use s3lite_types::reloc::readers::{GetObjectReader, PutObjReader};
use s3lite_types::reloc::replication::{
    REPLICATION_STATUS, ReplicateDecision, ReplicationState, VersionPurgeStatusType,
    replication_statuses_map, version_purge_statuses_map,
};
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use s3lite_types::reloc::usage::{DeletedObject, ObjectToDelete};
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use async_trait::async_trait;
use futures::future::BoxFuture;
use crate::internal::bucket::replication;
use crate::internal::hash;
use crate::admin_types;
use crate::s3_client::pkg::{encrypt, tags};
use s3lite_ctx::Ctx;
use crate::ports::locking::RWLocker;
use s3lite_types::cmd::bucket_options::BucketOptions;
use crate::ports::object::{
    BucketPrefix, CopyPartSpec, CopySpec, ListObjectsArgs, ListObjectsV2Args, ListUploadsArgs,
    ListVersionsArgs, ObjectLayer, ObjectRef, PartRef, PartsPage, ReadRequest, UploadRef,
};

// GetObject - TODO(aead): This function just acts as an adapter for GetObject tests and benchmarks
// since the GetObject method of the ObjectLayer interface has been removed. Once, the
// tests are adjusted to use GetObjectNInfo this function can be removed.
/// GetObjectTarget names the object GetObject reads: the byte range `[startOffset, startOffset + length)` and the
/// ETag the read is conditional on (empty: unconditional).
pub struct GetObjectTarget<'a> {
    pub bucket: &'a str,
    pub object: &'a str,
    pub start_offset: i64,
    pub length: i64,
    pub etag: &'a str,
}
