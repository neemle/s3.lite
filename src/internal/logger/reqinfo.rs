//! PORT OF go-src/internal/logger/reqinfo.go (172 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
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

// ReqField is a ReqInfo field that Go assigns in place through the shared *ReqInfo
// (`logger.GetReqInfo(ctx).BucketName = ...`). The value sits behind a lock: read it with
// get() (a copy) or read() (a guard), assign it with set().
pub struct ReqField<T>(parking_lot::RwLock<T>);

impl<T> ReqField<T> {
    pub fn new(v: T) -> Self {
        ReqField(parking_lot::RwLock::new(v))
    }

    // set assigns the field.
    pub fn set(&self, v: T) {
        *self.0.write() = v;
    }

    // read returns a read guard of the field.
    pub fn read(&self) -> parking_lot::RwLockReadGuard<'_, T> {
        self.0.read()
    }
}

impl<T: Clone> ReqField<T> {
    // get returns a copy of the field.
    pub fn get(&self) -> T {
        self.0.read().clone()
    }
}

impl<T: Default> Default for ReqField<T> {
    fn default() -> Self {
        ReqField::new(T::default())
    }
}

impl<T: Clone> Clone for ReqField<T> {
    fn clone(&self) -> Self {
        ReqField::new(self.get())
    }
}

impl<T: std::fmt::Debug> std::fmt::Debug for ReqField<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.read().fmt(f)
    }
}

impl<T> From<T> for ReqField<T> {
    fn from(v: T) -> Self {
        ReqField::new(v)
    }
}

impl<T: serde::Serialize> serde::Serialize for ReqField<T> {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        self.0.read().serialize(s)
    }
}

impl<'de, T: serde::Deserialize<'de>> serde::Deserialize<'de> for ReqField<T> {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        T::deserialize(d).map(ReqField::new)
    }
}

fn reqFieldIsEmpty(f: &ReqField<String>) -> bool {
    f.0.read().is_empty()
}

// ReqInfo stores the request info.
// Reading/writing directly to struct requires appropriate R/W lock.
// NOTE(port): the embedded sync.RWMutex guards `tags` here (see RLock/Lock below); the fields that Go assigns in
// place after the ReqInfo is shared (Cred, Owner, Region, BucketName, ObjectName, VersionID) are ReqFields.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct ReqInfo {
    pub RemoteHost: String,   // Client Host/IP
    pub Host: String,         // Node Host/IP
    pub UserAgent: String,    // User Agent
    pub DeploymentID: String, // x-minio-deployment-id
    pub RequestID: String,    // x-amz-request-id
    pub API: String,          // API name - GetObject PutObject NewMultipartUpload etc.
    #[serde(default, skip_serializing_if = "reqFieldIsEmpty")]
    pub BucketName: ReqField<String>, // Bucket name
    #[serde(default, skip_serializing_if = "reqFieldIsEmpty")]
    pub ObjectName: ReqField<String>, // Object name
    #[serde(default, skip_serializing_if = "reqFieldIsEmpty")]
    pub VersionID: ReqField<String>, // corresponding versionID for the object
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub Objects: Vec<ObjectVersion>, // Only set during MultiObject delete handler.
    #[serde(skip)]
    pub Cred: ReqField<auth::Credentials>,
    #[serde(skip)]
    pub Region: ReqField<String>,
    #[serde(skip)]
    pub Owner: ReqField<bool>,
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
            Owner: self.Owner.clone(),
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
        BucketName: bucket.to_string().into(),
        ObjectName: object.to_string().into(),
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

// Go mutates `logger.GetReqInfo(ctx).BucketName = ...` in place through the shared pointer; these setters are the
// Rust spelling of those assignments (see ReqField).
impl ReqInfo {
    pub fn set_cred(&self, v: auth::Credentials) {
        self.Cred.set(v);
    }
    pub fn set_owner(&self, v: bool) {
        self.Owner.set(v);
    }
    pub fn set_region(&self, v: String) {
        self.Region.set(v);
    }
    pub fn set_bucket_name(&self, v: String) {
        self.BucketName.set(v);
    }
    pub fn set_object_name(&self, v: String) {
        self.ObjectName.set(v);
    }
    pub fn set_version_id(&self, v: String) {
        self.VersionID.set(v);
    }
}

