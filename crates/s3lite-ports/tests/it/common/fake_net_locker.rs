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
// FakeNetLocker: a locker that grants every lock once per resource and refuses a second writer.
// ---------------------------------------------------------------------------------------------------------------
#[derive(Default)]
pub struct FakeNetLocker {
    pub held: Mutex<Vec<String>>,
    pub closed: Mutex<bool>,
}

#[async_trait]
impl s3lite_ports::ports::locking::NetLocker for FakeNetLocker {
    async fn r_lock(&self, ctx: tokio_util::sync::CancellationToken, args: s3lite_dsync::LockArgs) -> Result<bool> {
        Ok(true)
    }
    async fn lock_exclusive(&self, ctx: tokio_util::sync::CancellationToken, args: s3lite_dsync::LockArgs) -> Result<bool> {
        let mut held = self.held.lock().unwrap();
        if args.resources.iter().any(|resource| held.contains(resource)) {
            return Ok(false);
        }
        held.extend(args.resources.iter().cloned());
        Ok(true)
    }
    async fn r_unlock(&self, ctx: tokio_util::sync::CancellationToken, args: s3lite_dsync::LockArgs) -> Result<bool> {
        Ok(true)
    }
    async fn unlock_exclusive(&self, ctx: tokio_util::sync::CancellationToken, args: s3lite_dsync::LockArgs) -> Result<bool> {
        let mut held = self.held.lock().unwrap();
        let before = held.len();
        held.retain(|test_held| !args.resources.contains(test_held));
        Ok(held.len() != before)
    }
    async fn refresh(&self, ctx: tokio_util::sync::CancellationToken, args: s3lite_dsync::LockArgs) -> Result<bool> {
        Ok(args.resources.iter().all(|resource| self.held.lock().unwrap().contains(resource)))
    }
    async fn force_unlock(&self, ctx: tokio_util::sync::CancellationToken, args: s3lite_dsync::LockArgs) -> Result<bool> {
        self.held.lock().unwrap().clear();
        Ok(true)
    }
    fn string(&self) -> String {
        "fake-locker".to_string()
    }
    fn close(&self) -> Result<()> {
        *self.closed.lock().unwrap() = true;
        Ok(())
    }
    fn is_online(&self) -> bool {
        !*self.closed.lock().unwrap()
    }
    fn is_local(&self) -> bool {
        true
    }
}
