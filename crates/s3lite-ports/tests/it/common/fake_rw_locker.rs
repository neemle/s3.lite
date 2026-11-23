use s3lite_ports::ports::object::*;
use s3lite_ports::ports::storage::*;
use s3lite_admin_types as admin_types;
use s3lite_time::Timestamp;
use anyhow::{Result, anyhow};
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::dynamic_timeouts::DynamicTimeout;
use s3lite_kernel::domain::kernel::miscutil::ItemOrErr;
use s3lite_ports::cmd::engine_vocab::{ObjectLockState, RestoreRequestStatus};
use s3lite_ports::cmd::healing_tracker::HealingTracker;
use s3lite_ports::cmd::iam_cache::{IamCache, new_iam_cache};
use s3lite_ports::cmd::object_api_interface::{
    BucketOptions, DeleteBucketOptions, MakeBucketOptions, ObjectOptions, WalkOptions,
};
use s3lite_ports::cmd::warm_backend::{RemoteVersionID, WarmBackendGetOpts};
use s3lite_ports::ports::iam::{IAMStorageAPI, MappedPolicyKey};
use s3lite_ports::ports::locking::RWLocker;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_types::cmd::{
    BucketInfo, CheckPartsResp, CompletePart, DataUsageInfo, DeleteOptions, DiskInfo,
    DiskInfoOptions, Endpoint, FileInfo, FileInfoVersions, HTTPRangeSpec, ListMultipartsInfo,
    ListObjectVersionsInfo, ListObjectsInfo, ListObjectsV2Info, ListPartsInfo, MultipartInfo,
    NewMultipartUploadResult, ObjectInfo, ObjectPartInfo, PartInfo, RawFileInfo, RenameDataResp,
    RenameOptions, StatInfo, StorageInfo, UpdateMetadataOpts, VolInfo,
};
use s3lite_types::reloc::erasure::{
    BitrotVerifier, CopyObjectPlan, HealObjectFn, HealthOptions, HealthResult, ObjectLockRequest,
    WalkDirOptions,
};
use s3lite_types::reloc::iam::{
    GroupInfo, IAMUserType, IamRevisionIndex, IamWatchEvent, MappedPolicy, MappedPolicyMap,
    PolicyDoc, UserIdentity, UsersSysType,
};
use s3lite_types::reloc::locking::LockContext;
use s3lite_types::reloc::readers::{GetObjectReader, PutObjReader};
use s3lite_types::reloc::usage::{DeletedObject, ObjectToDelete};
use s3lite_types::reloc::usage_cache::{DataUsageCache, DataUsageEntry};
use s3lite_types::reloc::xl_consts::ReadOptions;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncRead, AsyncWrite};
use s3lite_etcd::cmd::Options;
use std::any::Any;
use s3lite_s3client::pkg::tags;

// ---------------------------------------------------------------------------------------------------------------
// FakeRWLocker: counts the unlocks it receives (namespace lock port).
// ---------------------------------------------------------------------------------------------------------------
#[derive(Default)]
pub struct FakeRWLocker {
    pub locks: Mutex<u32>,
    pub rlocks: Mutex<u32>,
    pub unlocks: Mutex<u32>,
    pub runlocks: Mutex<u32>,
}

#[async_trait]
impl RWLocker for FakeRWLocker {
    async fn get_lock(&self, ctx: &Ctx, timeout: &DynamicTimeout) -> Result<LockContext> {
        *self.locks.lock().unwrap() += 1;
        Ok(LockContext::default())
    }
    fn unlock_exclusive(&self, lk_ctx: LockContext) {
        *self.unlocks.lock().unwrap() += 1;
    }
    async fn get_r_lock(&self, ctx: &Ctx, timeout: &DynamicTimeout) -> Result<LockContext> {
        *self.rlocks.lock().unwrap() += 1;
        Ok(LockContext::default())
    }
    fn r_unlock(&self, lk_ctx: LockContext) {
        *self.runlocks.lock().unwrap() += 1;
    }
}
