use super::req_info::req_field_is_empty;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::internal::auth;
use crate::internal::logger::reqinfo::KeyVal;
use crate::internal::logger::reqinfo::ObjectVersion;
use crate::internal::logger::reqinfo::ReqField;

// ReqInfo stores the request info. Reading/writing directly to struct requires appropriate R/W lock. NOTE(port):
// the embedded sync.RWMutex guards `tags` here (see RLock/Lock below); the fields that the reference assigns in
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
    pub deployment_id: String, // x-<vendor>-deployment-id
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

// Additive (compile-fix): the reference copies ReqInfo by value; clone the tags under the read
// lock.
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
    // (the reference ranges over a copy of the tag, so an existing key keeps its old value there; the stored tag is
    // updated here.)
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

// The reference mutates `logger.GetReqInfo(ctx).BucketName = ...` in place through the shared pointer; these
// setters are the Rust spelling of those assignments (see ReqField).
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
