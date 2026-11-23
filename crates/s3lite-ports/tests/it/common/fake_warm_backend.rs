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
// FakeWarmBackend: a tier backend whose three probe calls can be scripted.
// ---------------------------------------------------------------------------------------------------------------
#[derive(Default)]
pub struct FakeWarmBackend {
    pub put_err: Option<fn() -> anyhow::Error>,
    pub get_err: Option<fn() -> anyhow::Error>,
    pub remove_err: Option<fn() -> anyhow::Error>,
    pub calls: Mutex<Vec<String>>,
    pub stored: Mutex<Vec<u8>>,
}

#[async_trait]
impl WarmBackend for FakeWarmBackend {
    async fn put(&self, object: &str, body: Box<dyn AsyncRead + Unpin + Send>, length: i64) -> Result<RemoteVersionID> {
        self.calls.lock().unwrap().push(format!("Put {object} {length}"));
        if let Some(put_err) = self.put_err {
            return Err(put_err());
        }
        let mut body = body;
        let mut buffer = Vec::new();
        tokio::io::AsyncReadExt::read_to_end(&mut body, &mut buffer).await?;
        *self.stored.lock().unwrap() = buffer;
        Ok(RemoteVersionID("v-1".to_string()))
    }
    async fn put_with_meta(&self, object: &str, body: Box<dyn AsyncRead + Unpin + Send>, length: i64, metadata: HashMap<String, String>) -> Result<RemoteVersionID> {
        self.put(object, body, length).await
    }
    async fn get_value(&self, object: &str, rv: RemoteVersionID, options: WarmBackendGetOpts) -> Result<Box<dyn AsyncRead + Unpin + Send>> {
        self.calls.lock().unwrap().push(format!("Get {object} [{rv}]"));
        if let Some(get_err) = self.get_err {
            return Err(get_err());
        }
        Ok(Box::new(std::io::Cursor::new(self.stored.lock().unwrap().clone())))
    }
    async fn remove_entries(&self, object: &str, rv: RemoteVersionID) -> Result<()> {
        self.calls.lock().unwrap().push(format!("Remove {object} [{rv}]"));
        match self.remove_err {
            Some(make_error) => Err(make_error()),
            None => Ok(()),
        }
    }
    async fn in_use(&self) -> Result<bool> {
        Ok(false)
    }
}
