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

// ExpirationOptions represents object options for object expiration at objectLayer.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct ExpirationOptions {
    #[serde(rename = "Expire")]
    pub expire: bool,
    // CheckedAllPools: the expiry was checked with the versions of the
    // object in all pools (checkExpiryAllPools). A set does not check it
    // again with the versions it holds alone.
    #[serde(rename = "CheckedAllPools")]
    pub checked_all_pools: bool,
    // ApprovedProtection: the Object Lock state of the version with which
    // the check approved its expiry. The set compares it with the state it
    // reads (checkedExpiryRefused). In memory only.
    #[serde(skip)]
    pub approved_protection: ObjectLockState,
}
