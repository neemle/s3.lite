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
use crate::cmd::object_api_interface::check_precondition_fn::CheckPreconditionFn;
use crate::cmd::object_api_interface::eval_metadata_fn::EvalMetadataFn;
use crate::cmd::object_api_interface::eval_retention_bypass_fn::EvalRetentionBypassFn;
use crate::cmd::object_api_interface::get_object_info_fn::GetObjectInfoFn;
use crate::cmd::object_api_interface::expiration_options::ExpirationOptions;
use crate::cmd::object_api_interface::transition_options::TransitionOptions;

// ObjectOptions represents object options for ObjectLayer object operations
#[derive(Clone, Default)]
pub struct ObjectOptions {
    pub server_side_encryption: Option<encrypt::ServerSide>,
    pub version_suspended: bool, // indicates if the bucket was previously versioned but is currently suspended.
    pub versioned: bool,        // indicates if the bucket is versioned
    pub version_id: String,      // Specifies the versionID which needs to be overwritten or read
    pub m_time: Timestamp,   // Is only set in POST/PUT operations
    pub expires: Timestamp, // Is only used in POST/PUT operations

    pub delete_marker: bool,            // Is only set in DELETE operations for delete marker replication
    pub check_dm_replication_ready: bool, // Is delete marker ready to be replicated - set only during HEAD
    pub tagging: bool,                 // Is only in GET/HEAD operations to return tagging metadata along with regular metadata and body.
    pub tagging_count: bool,            // GET/HEAD caller is authorized to receive object tag metadata.

    pub user_defined: HashMap<String, String>,        // only set in case of POST/PUT operations
    pub object_attributes: HashSet<String>,           // Attribute tags defined by the users for the GetObjectAttributes request
    pub max_parts: i32,                               // used in GetObjectAttributes. Signals how many parts we should return
    pub part_number_marker: i32,                       // used in GetObjectAttributes. Signals the part number after which results should be returned
    pub part_number: i32,                             // only useful in case of GetObject/HeadObject
    pub check_precond_fn: Option<CheckPreconditionFn>, // only set during GetObject/HeadObject/CopyObjectPart preconditional valuation
    pub eval_metadata_fn: Option<EvalMetadataFn>,      // only set for retention settings, meant to be used only when updating metadata in-place.
    pub delete_replication: ReplicationState,         // Represents internal replication state needed for Delete replication
    pub transition: TransitionOptions,
    pub expiration: ExpirationOptions,
    pub lifecycle_audit_event: LcAuditEvent,

    pub want_checksum: Option<hash::Checksum>, // x-amz-checksum-XXX checksum sent to PutObject/ CompleteMultipartUpload.
    pub want_checksum_type: String,             // explicit x-amz-checksum-type value on CompleteMultipartUpload.

    pub want_server_side_checksum_type: hash::ChecksumType, // if set, we compute a server-side checksum of this type

    pub no_decryption: bool,                                 // indicates if the stream must be decrypted.
    pub preserve_e_tag: String,                               // preserves this etag during a PUT call.
    pub no_lock: bool,                                       // indicates to lower layers if the caller is expecting to hold locks.
    pub has_if_match: bool,                                   // indicates if the request has If-Match header
    pub proxy_request: bool,                                 // only set for GET/HEAD in active-active replication scenario
    pub proxy_header_set: bool,                               // only set for GET/HEAD in active-active replication scenario
    pub replication_request: bool,                           // true only if replication request
    pub replication_source_tagging_timestamp: Timestamp,   // set if SrvSourceTaggingTimestamp received
    pub replication_source_legalhold_timestamp: Timestamp, // set if SrvSourceObjectLegalholdTimestamp received
    pub replication_source_retention_timestamp: Timestamp, // set if SrvSourceObjectRetentionTimestamp received
    pub replica_lock_reconcile: bool,                         // re-order a trusted replica write against the destination version under the object write lock
    pub delete_prefix: bool,                                 // set true to enforce a prefix deletion, only application for DeleteObject API,
    pub delete_prefix_object: bool,                           // set true when object's erasure set is resolvable by object name (using getHashedSetIndex)

    // DeleteAllVersions asks DeleteObject to purge every version of exactly
    // this key by version ID, for an ILM or batch expiry of all versions;
    // see erasureServerPools.deleteAllVersions. In memory only.
    pub delete_all_versions: bool,
    // DeleteAllLatest is the latest version that a batch expiry matched.
    // The purge of all versions only runs while it is still the latest.
    pub delete_all_latest: Option<Arc<DeleteAllMatch>>,
    // DeleteAllResult, when set, receives what a purge of all versions
    // confirmed, also when it fails part way.
    pub delete_all_result: Option<Arc<parking_lot::Mutex<DeleteAllResult>>>,
    // deleteAllAuthorize authorizes a batch purge of all versions, which
    // needs it, on every copy of every version the purge approved and every
    // revision of one that a drive holds, one of each distinct version ID
    // and tags, before it deletes any; its error refuses the key and is
    // returned. Set by batch expiration only, never from a request.
    pub delete_all_authorize: Option<Arc<dyn Fn(Vec<ObjectInfo>) -> futures::future::BoxFuture<'static, Result<()>> + Send + Sync>>,

    // Pools-layer version resolver; the caller holds the shared object lock.
    pub replica_object_info: Option<GetObjectInfoFn>,
    // Verifies protected content in every pool before a replica commits.
    pub replica_content_guard: Option<ReplicaContentGuardFn>,
    // Selected under the object locks, before copy encryption/compression.
    pub copy_plan: Option<Arc<CopyObjectPlan>>,

    // RefuseLockedOverwrite refuses, under the destination's write lock, a
    // write that would replace a stored version Object Lock protects: the
    // version it writes, or the version a delete marker it writes names.
    // It returns ObjectLocked. Set by batch replication pulls.
    pub refuse_locked_overwrite: bool,

    pub speedtest: bool, // object call specifically meant for SpeedTest code, set to 'true' when invoked by SpeedtestHandler.

    // Use the maximum parity (N/2), used when saving server configuration files
    pub max_parity: bool,

    // Provides a per object encryption function, allowing metadata encryption.
    pub encrypt_fn: Option<ObjectMetaEncryptFn>,

    // SkipDecommissioned set to 'true' if the call requires skipping the pool being decommissioned.
    // mainly set for certain WRITE operations.
    pub skip_decommissioned: bool,
    // SkipRebalancing should be set to 'true' if the call should skip pools
    // participating in a rebalance operation. Typically set for 'write' operations.
    pub skip_rebalancing: bool,

    pub src_pool_idx: i32, // set by PutObject/CompleteMultipart operations due to rebalance; used to prevent rebalance src, dst pools to be the same

    pub data_movement: bool, // indicates an going decommisionning or rebalacing

    pub prefix_enabled_fn: Option<Arc<dyn Fn(&str) -> bool + Send + Sync>>, // function which returns true if versioning is enabled on prefix

    // IndexCB will return any index created but the compression.
    // Object must have been read at this point.
    pub index_cb: Option<Arc<dyn Fn() -> Vec<u8> + Send + Sync>>,

    // InclFreeVersions indicates that free versions need to be included
    // when looking up a version by fi.VersionID
    pub incl_free_versions: bool,
    // SkipFreeVersion skips adding a free version when a tiered version is
    // being replaced. Used when expiring tiered content or retiring a copy
    // whose tier reference is still owned by another copy.
    pub skip_free_version: bool,

    pub metadata_chg: bool,                                   // is true if it is a metadata update operation.
    pub eval_retention_bypass_fn: Option<EvalRetentionBypassFn>, // only set for enforcing retention bypass on DeleteObject.

    pub fast_get_obj_info: bool, // Only for S3 Head/Get Object calls for now
    pub no_audit_log: bool,     // Only set for decom, rebalance, to avoid double audits.
}

impl ObjectOptions {
// SetReplicaStatus sets replica status and timestamp for delete operations in ObjectOptions
    pub fn set_replica_status(&mut self, state: replication::StatusType) {
        let object_options = self;
        object_options.delete_replication.replica_status = state;
        object_options.delete_replication.replica_time_stamp = utc_now();
    }

// DeleteMarkerReplicationStatus - returns replication status of delete marker from DeleteReplication state in ObjectOptions
    pub fn delete_marker_replication_status(&self) -> replication::StatusType {
        let object_options = self;
        object_options.delete_replication.composite_replication_status()
    }

// VersionPurgeStatus - returns version purge status from DeleteReplication state in ObjectOptions
    pub fn version_purge_status(&self) -> VersionPurgeStatusType {
        let object_options = self;
        object_options.delete_replication.composite_version_purge_status()
    }

// SetDeleteReplicationState sets the delete replication options.
    pub fn set_delete_replication_state(&mut self, dsc: ReplicateDecision, _v_id: &str) {
        let object_options = self;
        object_options.delete_replication = ReplicationState {
            replicate_decision_str: dsc.string(),
            ..Default::default()
        };
        match object_options.version_id.as_str() {
            "" => {
                object_options.delete_replication.replication_status_internal = dsc.pending_status();
                object_options.delete_replication.targets = replication_statuses_map(&object_options.delete_replication.replication_status_internal);
            }
            _ => {
                object_options.delete_replication.version_purge_status_internal = dsc.pending_status();
                object_options.delete_replication.purge_targets = version_purge_statuses_map(&object_options.delete_replication.version_purge_status_internal);
            }
        }
    }

// PutReplicationState gets ReplicationState for PUT operation from ObjectOptions
    pub fn put_replication_state(&self) -> ReplicationState {
        let object_options = self;
        let mut replication_state = ReplicationState::default();
        let Some(rstatus) = object_options.user_defined.get(&format!("{RESERVED_METADATA_PREFIX_LOWER}{REPLICATION_STATUS}")) else {
            return replication_state;
        };
        replication_state.replication_status_internal = rstatus.clone();
        replication_state.targets = replication_statuses_map(rstatus);
        replication_state
    }

// SetEvalMetadataFn sets the metadata evaluation function
    pub fn set_eval_metadata_fn(&mut self, f: EvalMetadataFn) {
        let object_options = self;
        object_options.eval_metadata_fn = Some(f);
    }

// SetEvalRetentionBypassFn sets the retention bypass function
    pub fn set_eval_retention_bypass_fn(&mut self, f: EvalRetentionBypassFn) {
        let object_options = self;
        object_options.eval_retention_bypass_fn = Some(f);
    }
}
