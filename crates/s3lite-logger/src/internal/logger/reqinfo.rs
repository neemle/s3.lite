//! PORT OF go-src/internal/logger/reqinfo.go (172 lines)
#![warn(unused_must_use)]
use crate::prelude::*;


use crate::internal::auth;

// Single Context type (architecture decision v1): Ctx.
pub use s3lite_ctx::Ctx;

// KeyVal - appended to ReqInfo.Tags
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct KeyVal {
    #[serde(rename = "Key")]
    pub key: String,
    #[serde(rename = "Val")]
    pub val: String,
}

// ObjectVersion object version key/versionId
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ObjectVersion {
    #[serde(rename = "ObjectName")]
    pub object_name: String,
    #[serde(rename = "VersionId", default, skip_serializing_if = "String::is_empty")]
    pub version_id: String,
}

// ReqField is a ReqInfo field that Go assigns in place through the shared *ReqInfo
// (`logger.GetReqInfo(ctx).BucketName = ...`). The value sits behind a lock: read it with
// get() (a copy) or read() (a guard), assign it with set().
pub struct ReqField<T>(parking_lot::RwLock<T>);

impl<T> ReqField<T> {
    pub fn new(value: T) -> Self {
        ReqField(parking_lot::RwLock::new(value))
    }

    // set assigns the field.
    pub fn set(&self, value: T) {
        *self.0.write() = value;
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
    fn from(value: T) -> Self {
        ReqField::new(value)
    }
}

impl<T: serde::Serialize> serde::Serialize for ReqField<T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        self.0.read().serialize(serializer)
    }
}

impl<'de, T: serde::Deserialize<'de>> serde::Deserialize<'de> for ReqField<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        T::deserialize(deserializer).map(ReqField::new)
    }
}

fn req_field_is_empty(f: &ReqField<String>) -> bool {
    f.0.read().is_empty()
}

// ReqInfo stores the request info.
// Reading/writing directly to struct requires appropriate R/W lock.
// NOTE(port): the embedded sync.RWMutex guards `tags` here (see RLock/Lock below); the fields that Go assigns in
// place after the ReqInfo is shared (Cred, Owner, Region, BucketName, ObjectName, VersionID) are ReqFields.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct ReqInfo {
    #[serde(rename = "RemoteHost")]
    pub remote_host: String,   // Client Host/IP
    #[serde(rename = "Host")]
    pub host: String,         // Node Host/IP
    #[serde(rename = "UserAgent")]
    pub user_agent: String,    // User Agent
    #[serde(rename = "DeploymentID")]
    pub deployment_id: String, // x-minio-deployment-id
    #[serde(rename = "RequestID")]
    pub request_id: String,    // x-amz-request-id
    #[serde(rename = "API")]
    pub api: String,          // API name - GetObject PutObject NewMultipartUpload etc.
    #[serde(rename = "BucketName")]
    #[serde(default, skip_serializing_if = "req_field_is_empty")]
    pub bucket_name: ReqField<String>, // Bucket name
    #[serde(rename = "ObjectName")]
    #[serde(default, skip_serializing_if = "req_field_is_empty")]
    pub object_name: ReqField<String>, // Object name
    #[serde(rename = "VersionID")]
    #[serde(default, skip_serializing_if = "req_field_is_empty")]
    pub version_id: ReqField<String>, // corresponding versionID for the object
    #[serde(rename = "Objects")]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub objects: Vec<ObjectVersion>, // Only set during MultiObject delete handler.
    #[serde(skip)]
    pub cred: ReqField<auth::Credentials>,
    #[serde(skip)]
    pub region: ReqField<String>,
    /// The region of the site (the `Region` of the error documents), set once with the request.
    #[serde(skip)]
    pub site_region: String,
    #[serde(skip)]
    pub owner: ReqField<bool>,
    #[serde(skip)]
    pub auth_type: String,
    #[serde(skip)]
    pub tags: parking_lot::RwLock<Vec<KeyVal>>, // Any additional info not accommodated by above fields (guarded by the embedded sync.RWMutex)
}

// Additive (compile-fix): Go copies ReqInfo by value; clone the tags under the read lock.
impl Clone for ReqInfo {
    fn clone(&self) -> ReqInfo {
        ReqInfo {
            remote_host: self.remote_host.clone(),
            host: self.host.clone(),
            user_agent: self.user_agent.clone(),
            deployment_id: self.deployment_id.clone(),
            request_id: self.request_id.clone(),
            api: self.api.clone(),
            bucket_name: self.bucket_name.clone(),
            object_name: self.object_name.clone(),
            version_id: self.version_id.clone(),
            objects: self.objects.clone(),
            cred: self.cred.clone(),
            region: self.region.clone(),
            site_region: self.site_region.clone(),
            owner: self.owner.clone(),
            auth_type: self.auth_type.clone(),
            tags: parking_lot::RwLock::new(self.tags.read().clone()),
        }
    }
}

// RequestOrigin - who sent a request and which call it is: the identity fields `new_req_info` fills (the empty string stays empty).
#[derive(Clone, Copy, Debug, Default)]
pub struct RequestOrigin<'a> {
    pub remote_host: &'a str,
    pub user_agent: &'a str,
    pub deployment_id: &'a str,
    pub request_id: &'a str,
    pub api: &'a str,
}

// NewReqInfo :
pub fn new_req_info(origin: &RequestOrigin<'_>, bucket: &str, object: &str) -> ReqInfo {
    ReqInfo {
        remote_host: origin.remote_host.to_string(),
        user_agent: origin.user_agent.to_string(),
        api: origin.api.to_string(),
        deployment_id: origin.deployment_id.to_string(),
        request_id: origin.request_id.to_string(),
        bucket_name: bucket.to_string().into(),
        object_name: object.to_string().into(),
        ..Default::default()
    }
}

impl ReqInfo {
    // RLock - read lock the embedded RWMutex (guards `tags`); drop the guard to RUnlock.
    pub fn r_lock(&self) -> parking_lot::RwLockReadGuard<'_, Vec<KeyVal>> {
        self.tags.read()
    }

    // Lock - write lock the embedded RWMutex (guards `tags`); drop the guard to Unlock.
    pub fn lock_exclusive(&self) -> parking_lot::RwLockWriteGuard<'_, Vec<KeyVal>> {
        self.tags.write()
    }

    // AppendTags - appends key/val to ReqInfo.tags
    pub fn append_tags(&self, key: &str, value: &str) -> Option<&ReqInfo> {
        let mut tags = self.lock_exclusive();
        tags.push(KeyVal { key: key.to_string(), val: value.to_string() });
        drop(tags);
        Some(self)
    }

    // SetTags - sets key/val to ReqInfo.tags
    // (Go ranges over a copy of the tag, so an existing key keeps its old value there; the stored tag is updated here.)
    pub fn set_tags(&self, key: &str, value: &str) -> Option<&ReqInfo> {
        let mut tags = self.lock_exclusive();
        match tags.iter_mut().find(|tag| tag.key == key) {
            Some(tag) => tag.val = value.to_string(),
            None => tags.push(KeyVal { key: key.to_string(), val: value.to_string() }),
        }
        drop(tags);
        Some(self)
    }

    // GetTags - returns the user defined tags
    pub fn get_tags(&self) -> Vec<KeyVal> {
        let tags = self.r_lock();
        let mut snapshot: Vec<KeyVal> = Vec::with_capacity(tags.len());
        snapshot.extend(tags.iter().cloned());
        snapshot
    }

    // GetTagsMap - returns the user defined tags in a map structure
    pub fn get_tags_map(&self) -> HashMap<String, String> {
        let tags = self.r_lock();
        let mut map: HashMap<String, String> = HashMap::with_capacity(tags.len());
        for tag in tags.iter() {
            map.insert(tag.key.clone(), tag.val.clone());
        }
        map
    }

    // PopulateTagsMap - returns the user defined tags in a map structure
    pub fn populate_tags_map(&self, tags_map: Option<&mut HashMap<String, String>>) {
        let Some(tags_map) = tags_map else { return };
        let tags = self.r_lock();
        for tag in tags.iter() {
            tags_map.insert(tag.key.clone(), tag.val.clone());
        }
    }
}

// SetReqInfo sets ReqInfo in the context.
pub fn set_req_info(ctx: &Ctx, request: impl Into<Arc<ReqInfo>>) -> Ctx {
    let request: Arc<ReqInfo> = request.into();
    ctx.with_value(request)
}

// The ReqInfo of the context; a context without one carries an empty value (the entry then logs as `SYSTEM`).
pub(crate) fn request_info(ctx: &Ctx) -> Arc<ReqInfo> {
    ctx.value::<Arc<ReqInfo>>().unwrap_or_default()
}

// GetReqInfo returns the ReqInfo of the context: always `Some` (Go's nil check stays valid for the callers).
pub fn get_req_info(ctx: &Ctx) -> Option<Arc<ReqInfo>> {
    Some(request_info(ctx))
}

/// Go `logger.GetReqInfo(ctx).SetTags(...)` -- GetReqInfo returns `Option<Arc<ReqInfo>>` here; these are the
/// nil-tolerant method forwards on that pointer.
pub trait ReqInfoPtr {
    fn set_tags(&self, key: &str, value: &str);
    fn append_tags(&self, key: &str, value: &str);
    fn get_tags(&self) -> Vec<KeyVal>;
    fn get_tags_map(&self) -> HashMap<String, String>;
}

impl ReqInfoPtr for Option<Arc<ReqInfo>> {
    fn set_tags(&self, key: &str, value: &str) {
        if let Some(info) = self {
            info.set_tags(key, value);
        }
    }
    fn append_tags(&self, key: &str, value: &str) {
        if let Some(info) = self {
            info.append_tags(key, value);
        }
    }
    fn get_tags(&self) -> Vec<KeyVal> {
        match self {
            Some(info) => info.get_tags(),
            None => Vec::new(),
        }
    }
    fn get_tags_map(&self) -> HashMap<String, String> {
        match self {
            Some(info) => info.get_tags_map(),
            None => HashMap::new(),
        }
    }
}

// Go mutates `logger.GetReqInfo(ctx).BucketName = ...` in place through the shared pointer; these setters are the
// Rust spelling of those assignments (see ReqField).
impl ReqInfo {
    pub fn set_cred(&self, credentials: auth::Credentials) {
        self.cred.set(credentials);
    }
    pub fn set_owner(&self, owner: bool) {
        self.owner.set(owner);
    }
    pub fn set_region(&self, region: String) {
        self.region.set(region);
    }
    pub fn set_bucket_name(&self, bucket_name: String) {
        self.bucket_name.set(bucket_name);
    }
    pub fn set_object_name(&self, object_name: String) {
        self.object_name.set(object_name);
    }
    pub fn set_version_id(&self, version_id: String) {
        self.version_id.set(version_id);
    }
}

