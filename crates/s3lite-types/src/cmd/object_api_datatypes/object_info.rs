use s3lite_time::Timestamp;
use crate::cmd::xl_storage_format_v1::ObjectPartInfo;
use crate::reloc::readers::PutObjReader;
use crate::reloc::replication::{ReplicateDecision, ReplicationState, ResyncDecision, VersionPurgeStatusType};
use crate::reloc::usage_cache::{
    DATA_USAGE_BUCKET_LEN, DATA_USAGE_BUCKET_LEN_V1, DATA_USAGE_VERSION_LEN,
    OBJECTS_HISTOGRAM_INTERVALS, OBJECTS_HISTOGRAM_INTERVALS_V1, OBJECTS_VERSION_COUNT_INTERVALS,
    ObjectHistogramInterval, TierStats, msgp,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use chrono::Utc;
use crate::internal::bucket::replication;
use crate::internal::hash;
use crate::admin_types;
use crate::cmd::object_api_datatypes::transitioned_object::TransitionedObject;

// ObjectInfo - represents object metadata.
impl std::fmt::Debug for ObjectInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ObjectInfo")
            .field("Bucket", &self.bucket)
            .field("Name", &self.name)
            .field("VersionID", &self.version_id)
            .field("Size", &self.size)
            .field("ETag", &self.e_tag)
            .field("ModTime", &self.mod_time)
            .field("DeleteMarker", &self.delete_marker)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct ObjectInfo {
    // Name of the bucket.
    #[serde(rename = "Bucket")]
    pub bucket: String,

    // Name of the object.
    #[serde(rename = "Name")]
    pub name: String,

    // Date and time when the object was last modified.
    #[serde(rename = "ModTime")]
    pub mod_time: Timestamp,

    // Total object size.
    #[serde(rename = "Size")]
    pub size: i64,

    // Actual size is the real size of the object uploaded by client.
    #[serde(rename = "ActualSize")]
    pub actual_size: Option<i64>,

    // IsDir indicates if the object is prefix.
    #[serde(rename = "IsDir")]
    pub is_dir: bool,

    // Hex encoded unique entity tag of the object.
    #[serde(rename = "ETag")]
    pub e_tag: String,

    // Version ID of this object.
    #[serde(rename = "VersionID")]
    pub version_id: String,

    // IsLatest indicates if this is the latest current version
    // latest can be true for delete marker or a version.
    #[serde(rename = "IsLatest")]
    pub is_latest: bool,

    // DeleteMarker indicates if the versionId corresponds
    // to a delete marker on an object.
    #[serde(rename = "DeleteMarker")]
    pub delete_marker: bool,

    // Transitioned object information
    #[serde(rename = "TransitionedObject")]
    pub transitioned_object: TransitionedObject,

    // RestoreExpires indicates date a restored object expires
    #[serde(rename = "RestoreExpires")]
    pub restore_expires: Timestamp,

    // RestoreOngoing indicates if a restore is in progress
    #[serde(rename = "RestoreOngoing")]
    pub restore_ongoing: bool,

    // A standard MIME type describing the format of the object.
    #[serde(rename = "ContentType")]
    pub content_type: String,

    // Specifies what content encodings have been applied to the object and thus
    // what decoding mechanisms must be applied to obtain the object referenced
    // by the Content-Type header field.
    #[serde(rename = "ContentEncoding")]
    pub content_encoding: String,

    // Date and time at which the object is no longer able to be cached
    #[serde(rename = "Expires")]
    pub expires: Timestamp,

    // Cache-Control - Specifies caching behavior along the request/reply chain
    #[serde(rename = "CacheControl")]
    pub cache_control: String,

    // Specify object storage class
    #[serde(rename = "StorageClass")]
    pub storage_class: String,

    #[serde(rename = "ReplicationStatusInternal")]
    pub replication_status_internal: String,
    #[serde(rename = "ReplicationStatus")]
    pub replication_status: replication::StatusType,
    // User-Defined metadata
    #[serde(rename = "UserDefined")]
    pub user_defined: HashMap<String, String>,

    // User-Defined object tags
    #[serde(rename = "UserTags")]
    pub user_tags: String,

    // List of individual parts, maximum size of upto 10,000
    #[serde(skip)]
    pub parts: Vec<ObjectPartInfo>,

    // Implements writer and reader used by CopyObject API
    #[serde(skip)]
    pub writer: Option<Arc<tokio::sync::Mutex<Box<dyn tokio::io::AsyncWrite + Unpin + Send>>>>,
    #[serde(skip)]
    pub reader: Option<Arc<hash::Reader>>,
    #[serde(skip)]
    pub put_obj_reader: Option<Arc<PutObjReader>>,

    #[serde(rename = "metadataOnly")]
    pub metadata_only: bool,
    #[serde(rename = "versionOnly")]
    pub version_only: bool, // adds a new version, only used by CopyObject
    #[serde(rename = "keyRotation")]
    pub key_rotation: bool,

    // Date and time when the object was last accessed.
    #[serde(rename = "AccTime")]
    pub acc_time: Timestamp,

    #[serde(rename = "Legacy")]
    pub legacy: bool, // indicates object on disk is in legacy data format

    // internal representation of version purge status
    #[serde(rename = "VersionPurgeStatusInternal")]
    pub version_purge_status_internal: String,
    #[serde(rename = "VersionPurgeStatus")]
    pub version_purge_status: VersionPurgeStatusType,

    #[serde(rename = "replicationDecision")]
    pub replication_decision: String, // internal representation of replication decision for use by DeleteObject handler
    // The total count of all versions of this object
    #[serde(rename = "NumVersions")]
    pub num_versions: i32,
    //  The modtime of the successor object version if any
    #[serde(rename = "SuccessorModTime")]
    pub successor_mod_time: Timestamp,

    // Checksums added on upload.
    // Encoded, maybe encrypted.
    #[serde(rename = "Checksum")]
    pub checksum: Vec<u8>,

    // Inlined
    #[serde(rename = "Inlined")]
    pub inlined: bool,

    #[serde(rename = "DataBlocks")]
    pub data_blocks: i32,
    #[serde(rename = "ParityBlocks")]
    pub parity_blocks: i32,
}

impl ObjectInfo {
// ExpiresStr returns a stringified version of Expires header in http.TimeFormat
    pub fn expires_str(&self) -> String {
        let object_info = self;
        let mut expires = String::new();
        // !o.Expires.IsZero()
        if !msgp::time_is_go_zero(&object_info.expires) {
            expires = object_info.expires.with_timezone(&Utc).format("%a, %d %b %Y %H:%M:%S GMT").to_string();
        }
        expires
    }

// Clone - Returns a cloned copy of current objectInfo
    pub fn duplicate(&self) -> ObjectInfo {
        let object_info = self;
        let mut cinfo = ObjectInfo {
            bucket: object_info.bucket.clone(),
            name: object_info.name.clone(),
            mod_time: object_info.mod_time,
            size: object_info.size,
            is_dir: object_info.is_dir,
            e_tag: object_info.e_tag.clone(),
            version_id: object_info.version_id.clone(),
            is_latest: object_info.is_latest,
            delete_marker: object_info.delete_marker,
            transitioned_object: object_info.transitioned_object.clone(),
            restore_expires: object_info.restore_expires,
            restore_ongoing: object_info.restore_ongoing,
            content_type: object_info.content_type.clone(),
            content_encoding: object_info.content_encoding.clone(),
            expires: object_info.expires,
            storage_class: object_info.storage_class.clone(),
            replication_status: object_info.replication_status.clone(),
            user_tags: object_info.user_tags.clone(),
            ..Default::default()
        };
        cinfo.copy_parts_and_state_from(object_info);
        cinfo.user_defined = HashMap::with_capacity(object_info.user_defined.len());
        cinfo.user_defined.extend(object_info.user_defined.iter().map(|(k, value)| (k.clone(), value.clone())));
        cinfo
    }

// copyPartsAndStateFrom - the parts, the streams and the internal state fields of `Clone`.
    fn copy_parts_and_state_from(&mut self, other: &ObjectInfo) {
        self.parts = other.parts.clone();
        self.writer = other.writer.clone();
        self.reader = other.reader.clone();
        self.put_obj_reader = other.put_obj_reader.clone();
        self.metadata_only = other.metadata_only;
        self.version_only = other.version_only;
        self.key_rotation = other.key_rotation;
        self.acc_time = other.acc_time;
        self.legacy = other.legacy;
        self.version_purge_status = other.version_purge_status.clone();
        self.num_versions = other.num_versions;
        self.successor_mod_time = other.successor_mod_time;
        self.replication_status_internal = other.replication_status_internal.clone();
        self.version_purge_status_internal = other.version_purge_status_internal.clone();
    }

pub fn tier_stats(&self) -> TierStats {
        let object_info = self;
        let mut ts = TierStats {
            total_size: object_info.size as u64,
            num_versions: 1,
            ..Default::default()
        };
        // the current version of an object is accounted towards objects count
        if object_info.is_latest {
            ts.num_objects = 1;
        }
        ts
    }
}
