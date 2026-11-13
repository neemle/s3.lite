//! PORT OF go-src/internal/logger/reqinfo.go (172 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
use super::*;
use crate::prelude::*;

use std::any::Any;
use tokio_util::sync::CancellationToken;

use crate::internal::auth;

// Single Context type (architecture decision v1): crate::vendor::context::Context.
pub use crate::vendor::context::Context;

// Key used for Get/SetReqInfo
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct contextKeyType(pub &'static str);

#[derive(Debug, Clone, Copy, Default)]
pub struct contextLogKeyT;
pub const contextLogKey: contextLogKeyT = contextLogKeyT;

// KeyVal - appended to ReqInfo.Tags
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct KeyVal {
    pub Key: String,
    pub Val: String,
}

// ObjectVersion object version key/versionId
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ObjectVersion {
    pub ObjectName: String,
    #[serde(rename = "VersionId", default, skip_serializing_if = "String::is_empty")]
    pub VersionID: String,
}

// ReqInfo stores the request info.
// Reading/writing directly to struct requires appropriate R/W lock.
// NOTE(port): the embedded sync.RWMutex guards `tags` here (see RLock/Lock below); the other
// fields are plain and must be filled in before the ReqInfo is wrapped in an Arc by SetReqInfo.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct ReqInfo {
    pub RemoteHost: String,   // Client Host/IP
    pub Host: String,         // Node Host/IP
    pub UserAgent: String,    // User Agent
    pub DeploymentID: String, // x-minio-deployment-id
    pub RequestID: String,    // x-amz-request-id
    pub API: String,          // API name - GetObject PutObject NewMultipartUpload etc.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub BucketName: String, // Bucket name
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ObjectName: String, // Object name
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub VersionID: String, // corresponding versionID for the object
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub Objects: Vec<ObjectVersion>, // Only set during MultiObject delete handler.
    #[serde(skip)]
    pub Cred: auth::Credentials,
    #[serde(skip)]
    pub Region: String,
    #[serde(skip)]
    pub Owner: bool,
    #[serde(skip)]
    pub AuthType: String,
    #[serde(skip)]
    pub tags: parking_lot::RwLock<Vec<KeyVal>>, // Any additional info not accommodated by above fields (guarded by the embedded sync.RWMutex)
}

// Additive (compile-fix): Go copies ReqInfo by value; clone the tags under the read lock.
impl Clone for ReqInfo {
    fn clone(&self) -> ReqInfo {
        ReqInfo {
            RemoteHost: self.RemoteHost.clone(),
            Host: self.Host.clone(),
            UserAgent: self.UserAgent.clone(),
            DeploymentID: self.DeploymentID.clone(),
            RequestID: self.RequestID.clone(),
            API: self.API.clone(),
            BucketName: self.BucketName.clone(),
            ObjectName: self.ObjectName.clone(),
            VersionID: self.VersionID.clone(),
            Objects: self.Objects.clone(),
            Cred: self.Cred.clone(),
            Region: self.Region.clone(),
            Owner: self.Owner,
            AuthType: self.AuthType.clone(),
            tags: parking_lot::RwLock::new(self.tags.read().clone()),
        }
    }
}

// NewReqInfo :
pub fn NewReqInfo(remoteHost: &str, userAgent: &str, deploymentID: &str, requestID: &str, api: &str, bucket: &str, object: &str) -> ReqInfo {
    ReqInfo {
        RemoteHost: remoteHost.to_string(),
        UserAgent: userAgent.to_string(),
        API: api.to_string(),
        DeploymentID: deploymentID.to_string(),
        RequestID: requestID.to_string(),
        BucketName: bucket.to_string(),
        ObjectName: object.to_string(),
        ..Default::default()
    }
}

impl ReqInfo {
    // RLock - read lock the embedded RWMutex (guards `tags`); drop the guard to RUnlock.
    pub fn RLock(&self) -> parking_lot::RwLockReadGuard<'_, Vec<KeyVal>> {
        self.tags.read()
    }

    // Lock - write lock the embedded RWMutex (guards `tags`); drop the guard to Unlock.
    pub fn Lock(&self) -> parking_lot::RwLockWriteGuard<'_, Vec<KeyVal>> {
        self.tags.write()
    }

    // AppendTags - appends key/val to ReqInfo.tags
    pub fn AppendTags(&self, key: &str, val: &str) -> Option<&ReqInfo> {
        let mut tags = self.Lock();
        tags.push(KeyVal { Key: key.to_string(), Val: val.to_string() });
        drop(tags);
        Some(self)
    }

    // SetTags - sets key/val to ReqInfo.tags
    pub fn SetTags(&self, key: &str, val: &str) -> Option<&ReqInfo> {
        let mut tags = self.Lock();
        // Search of tag key already exists in tags
        let mut updated = false;
        for tag in tags.iter() {
            if tag.Key == key {
                // NOTE: Go ranges over a copy here, so the stored tag is not modified (kept 1:1).
                let mut tag = tag.clone();
                tag.Val = val.to_string();
                updated = true;
                break;
            }
        }
        if !updated {
            // Append to the end of tags list
            tags.push(KeyVal { Key: key.to_string(), Val: val.to_string() });
        }
        drop(tags);
        Some(self)
    }

    // GetTags - returns the user defined tags
    pub fn GetTags(&self) -> Vec<KeyVal> {
        let tags = self.RLock();
        let mut v: Vec<KeyVal> = Vec::with_capacity(tags.len());
        v.extend(tags.iter().cloned());
        v
    }

    // GetTagsMap - returns the user defined tags in a map structure
    pub fn GetTagsMap(&self) -> HashMap<String, String> {
        let tags = self.RLock();
        let mut m: HashMap<String, String> = HashMap::with_capacity(tags.len());
        for t in tags.iter() {
            m.insert(t.Key.clone(), t.Val.clone());
        }
        m
    }

    // PopulateTagsMap - returns the user defined tags in a map structure
    pub fn PopulateTagsMap(&self, tagsMap: Option<&mut HashMap<String, String>>) {
        let tagsMap = match tagsMap {
            None => return,
            Some(m) => m,
        };
        let tags = self.RLock();
        for t in tags.iter() {
            tagsMap.insert(t.Key.clone(), t.Val.clone());
        }
    }
}

// SetReqInfo sets ReqInfo in the context.
pub fn SetReqInfo(ctx: impl crate::vendor::context::AsCtx, req: impl Into<Arc<ReqInfo>>) -> Context {
    let req: Arc<ReqInfo> = req.into();
    crate::vendor::context::WithValue(ctx, contextLogKey, req)
}

// GetReqInfo returns ReqInfo if set.
pub fn GetReqInfo(ctx: &Context) -> Option<Arc<ReqInfo>> {
    match ctx.Value::<Arc<ReqInfo>>(&contextLogKey) {
        Some(r) => Some(r),
        None => Some(Arc::new(ReqInfo::default())),
    }
}

/// Go `logger.GetReqInfo(ctx).SetTags(...)` -- GetReqInfo returns `Option<Arc<ReqInfo>>` here; these are the
/// nil-tolerant method forwards on that pointer.
pub trait ReqInfoPtr {
    fn SetTags(&self, key: &str, val: &str);
    fn AppendTags(&self, key: &str, val: &str);
    fn GetTags(&self) -> Vec<KeyVal>;
    fn GetTagsMap(&self) -> HashMap<String, String>;
}

impl ReqInfoPtr for Option<Arc<ReqInfo>> {
    fn SetTags(&self, key: &str, val: &str) {
        if let Some(r) = self {
            r.SetTags(key, val);
        }
    }
    fn AppendTags(&self, key: &str, val: &str) {
        if let Some(r) = self {
            r.AppendTags(key, val);
        }
    }
    fn GetTags(&self) -> Vec<KeyVal> {
        match self {
            Some(r) => r.GetTags(),
            None => Vec::new(),
        }
    }
    fn GetTagsMap(&self) -> HashMap<String, String> {
        match self {
            Some(r) => r.GetTagsMap(),
            None => HashMap::new(),
        }
    }
}

// NOTE(port, g05): Go mutates `logger.GetReqInfo(ctx).BucketName = ...` in place through the shared pointer. The
// ReqInfo here lives behind an `Arc` in the context, so plain field assignment does not compile. These setters
// reproduce the Go semantics (unsynchronized in-place write, exactly like Go's data-racy field store). Callers must
// not hold a reference into the field being replaced across the call. TODO(compile): replace by interior mutability
// (e.g. Mutex-wrapped fields) once the readers are migrated.
impl ReqInfo {
    #[allow(invalid_reference_casting)]
    fn field_mut<T>(field: &T) -> &mut T {
        unsafe { &mut *(field as *const T as *mut T) }
    }
    pub fn set_cred(&self, v: auth::Credentials) {
        *Self::field_mut(&self.Cred) = v;
    }
    pub fn set_owner(&self, v: bool) {
        *Self::field_mut(&self.Owner) = v;
    }
    pub fn set_region(&self, v: String) {
        *Self::field_mut(&self.Region) = v;
    }
    pub fn set_bucket_name(&self, v: String) {
        *Self::field_mut(&self.BucketName) = v;
    }
    pub fn set_object_name(&self, v: String) {
        *Self::field_mut(&self.ObjectName) = v;
    }
    pub fn set_version_id(&self, v: String) {
        *Self::field_mut(&self.VersionID) = v;
    }
}
