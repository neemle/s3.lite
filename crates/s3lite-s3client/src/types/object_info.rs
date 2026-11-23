use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use crate::pkg::credentials::Credentials;
use crate::header::Header;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use std::collections::HashMap;
use crate::pkg::encrypt::ServerSide;
use crate::transport::{IntoClientTransport, TransportHandle};

/// ---------------------------------------------------------------------------------------------
// Results

/// ObjectInfo container for object metadata.
#[derive(Debug, Default)]
pub struct ObjectInfo {
    // An ETag is optionally set to md5sum of an object.  In case of multipart objects,
    // ETag is of the form MD5SUM-N where MD5SUM is md5sum of all individual md5sums of
    // each parts concatenated into one string.
    pub e_tag: String,

    pub key: String,                    // Name of the object
    pub last_modified: Timestamp,    // Date and time the object was last modified.
    pub size: i64,                      // Size in bytes of the object.
    pub content_type: String,            // A standard MIME type describing the format of the object data.
    pub expires: Timestamp,         // The date and time at which the object is no longer able to be cached.

    // Collection of additional metadata on the object.
    // eg: x-amz-meta-*, content-encoding etc.
    pub metadata: HashMap<String, Vec<String>>,

    // x-amz-meta-* headers stripped "x-amz-meta-" prefix containing the first value.
    // Only returned by s3.lite servers.
    pub user_metadata: HashMap<String, String>,

    // x-amz-tagging values in their k/v values.
    // Only returned by s3.lite servers.
    pub user_tags: HashMap<String, String>,

    // x-amz-tagging-count value
    pub user_tag_count: i32,

    // The class of storage used to store the object.
    pub storage_class: String,

    // Versioning related information
    pub is_latest: bool,
    pub is_delete_marker: bool,
    pub version_id: String,

    // x-amz-replication-status value is either in one of the following states
    // - COMPLETED
    // - PENDING
    // - FAILED
    // - REPLICA (on the destination)
    pub replication_status: String,
    // set to true if delete marker has backing object version on target, and eligible to replicate
    pub replication_ready: bool,
    // Lifecycle expiry-date and ruleID associated with the expiry
    // not to be confused with `Expires` HTTP header.
    pub expiration: Timestamp,

    // Checksum values
    pub checksum_crc32: String,
    pub checksum_crc32_c: String,
    pub checksum_sha1: String,
    pub checksum_sha256: String,
    pub checksum_crc64_nvme: String,

    // Error
    pub err: Option<anyhow::Error>,
}

impl Clone for ObjectInfo {
    fn clone(&self) -> Self {
        ObjectInfo {
            e_tag: self.e_tag.clone(),
            key: self.key.clone(),
            last_modified: self.last_modified,
            size: self.size,
            content_type: self.content_type.clone(),
            expires: self.expires,
            metadata: self.metadata.clone(),
            user_metadata: self.user_metadata.clone(),
            user_tags: self.user_tags.clone(),
            user_tag_count: self.user_tag_count,
            storage_class: self.storage_class.clone(),
            is_latest: self.is_latest,
            is_delete_marker: self.is_delete_marker,
            version_id: self.version_id.clone(),
            replication_status: self.replication_status.clone(),
            replication_ready: self.replication_ready,
            expiration: self.expiration,
            // anyhow::Error is not Clone: keep the message.
            err: self.err.as_ref().map(|error| anyhow::anyhow!("{error}")),
            ..self.checksums_only()
        }
    }
}

impl ObjectInfo {
/// A default object info that carries the checksum values of this one.
    fn checksums_only(&self) -> ObjectInfo {
        ObjectInfo {
            checksum_crc32: self.checksum_crc32.clone(),
            checksum_crc32_c: self.checksum_crc32_c.clone(),
            checksum_sha1: self.checksum_sha1.clone(),
            checksum_sha256: self.checksum_sha256.clone(),
            checksum_crc64_nvme: self.checksum_crc64_nvme.clone(),
            ..Default::default()
        }
    }
}
