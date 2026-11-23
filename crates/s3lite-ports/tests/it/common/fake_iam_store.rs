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
use crate::common::unsupported_ctx::unsupported;

// ---------------------------------------------------------------------------------------------------------------
// FakeIamStore: the IAM storage port with an empty cache; the loaders are not part of the double.
// ---------------------------------------------------------------------------------------------------------------
pub struct FakeIamStore {
    pub cache: Arc<parking_lot::RwLock<IamCache>>,
}

impl FakeIamStore {
pub fn new() -> Self {
        FakeIamStore { cache: Arc::new(parking_lot::RwLock::new(new_iam_cache())) }
    }
}

#[async_trait]
impl IAMStorageAPI for FakeIamStore {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn cache_lock(&self) -> &Arc<parking_lot::RwLock<IamCache>> {
        &self.cache
    }
    fn get_users_sys_type(&self) -> UsersSysType {
        UsersSysType::default()
    }
    fn revision_index(&self) -> Arc<IamRevisionIndex> {
        Arc::new(IamRevisionIndex::default())
    }
    async fn load_policy_doc(&self, ctx: &Ctx, policy: &str, map: &mut HashMap<String, PolicyDoc>) -> Result<()> {
        unsupported("loadPolicyDoc")
    }
    async fn load_policy_doc_with_retry(     &self,     ctx: &Ctx,     policy: &str,     map: &mut HashMap<String, PolicyDoc>,     retries: i64,   ) -> Result<()> {
        unsupported("loadPolicyDocWithRetry")
    }
    async fn load_policy_docs(&self, ctx: &Ctx, map: &mut HashMap<String, PolicyDoc>) -> Result<()> {
        unsupported("loadPolicyDocs")
    }
    async fn load_user(     &self,     ctx: &Ctx,     user: &str,     user_type: IAMUserType,     map: &mut HashMap<String, UserIdentity>,   ) -> Result<()> {
        unsupported("loadUser")
    }
    async fn load_secret_key(&self, ctx: &Ctx, user: &str, user_type: IAMUserType) -> Result<String> {
        unsupported("loadSecretKey")
    }
    async fn load_users(     &self,     ctx: &Ctx,     user_type: IAMUserType,     map: &mut HashMap<String, UserIdentity>,   ) -> Result<()> {
        unsupported("loadUsers")
    }
    async fn load_group(&self, ctx: &Ctx, group: &str, map: &mut HashMap<String, GroupInfo>) -> Result<()> {
        unsupported("loadGroup")
    }
    async fn load_groups(&self, ctx: &Ctx, map: &mut HashMap<String, GroupInfo>) -> Result<()> {
        unsupported("loadGroups")
    }
    async fn load_mapped_policy(     &self,     ctx: &Ctx,     key: MappedPolicyKey<'_>,     mapped_policy_map: &MappedPolicyMap,   ) -> Result<()> {
        unsupported("loadMappedPolicy")
    }
    async fn load_mapped_policy_with_retry(     &self,     ctx: &Ctx,     key: MappedPolicyKey<'_>,     mapped_policy_map: &MappedPolicyMap,     retries: i64,   ) -> Result<()> {
        unsupported("loadMappedPolicyWithRetry")
    }
    async fn load_mapped_policies(     &self,     ctx: &Ctx,     user_type: IAMUserType,     is_group: bool,     mapped_policy_map: &MappedPolicyMap,   ) -> Result<()> {
        unsupported("loadMappedPolicies")
    }
    async fn save_iam_config(     &self,     ctx: &Ctx,     item: &(dyn Any + Send + Sync),     path: &str,     opts: Vec<Options>,   ) -> Result<()> {
        unsupported("saveIAMConfig")
    }
    async fn load_iam_config(&self, ctx: &Ctx, item: &mut (dyn Any + Send + Sync), path: &str) -> Result<()> {
        unsupported("loadIAMConfig")
    }
    async fn delete_iam_config(&self, ctx: &Ctx, path: &str) -> Result<()> {
        unsupported("deleteIAMConfig")
    }
}
