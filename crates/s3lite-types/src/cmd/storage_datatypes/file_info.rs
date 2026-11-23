use crate::internal::ioutil as xioutil;
use s3lite_time::Timestamp;
use crate::cmd::xl_storage_format_v1::{ErasureInfo, ObjectPartInfo};
use crate::domain::types::last_minute::AccElem;
use crate::reloc::replication::ReplicationState;
use crate::reloc::xl_consts::NULL_VERSION_ID;
use std::collections::HashMap;
use serde::{Deserialize, Serialize};
use crate::reloc::erasure::{ERASURE_ALGORITHM, VERSION_PURGE_STATUS_KEY, hash_order};
use crate::reloc::misc::BLOCK_SIZE_V2;
use crate::reloc::reserved::{RESERVED_METADATA_PREFIX, RESERVED_METADATA_PREFIX_LOWER};
use crate::internal::crypto;

// FileInfo - represents file stat information.
// The above means that any added/deleted fields are incompatible.
// Make sure to bump the internode version at storage-rest-common.go
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct FileInfo {
    // Name of the volume.
    #[serde(rename = "v", default, skip_serializing_if = "String::is_empty")]
    pub volume: String,

    // Name of the file.
    #[serde(rename = "n", default, skip_serializing_if = "String::is_empty")]
    pub name: String,

    // Version of the file.
    #[serde(rename = "vid", default, skip_serializing_if = "String::is_empty")]
    pub version_id: String,

    // Indicates if the version is the latest
    #[serde(rename = "is")]
    pub is_latest: bool,

    // Deleted is set when this FileInfo represents
    // a deleted marker for a versioned bucket.
    #[serde(rename = "del")]
    pub deleted: bool,

    // TransitionStatus is set to Pending/Complete for transitioned
    // entries based on state of transition
    #[serde(rename = "ts")]
    pub transition_status: String,
    // TransitionedObjName is the object name on the remote tier corresponding
    // to object (version) on the source tier.
    #[serde(rename = "to")]
    pub transitioned_obj_name: String,
    // TransitionTier is the storage class label assigned to remote tier.
    #[serde(rename = "tt")]
    pub transition_tier: String,
    // TransitionVersionID stores a version ID of the object associate
    // with the remote tier.
    #[serde(rename = "tv")]
    pub transition_version_id: String,
    // ExpireRestored indicates that the restored object is to be expired.
    #[serde(rename = "exp")]
    pub expire_restored: bool,

    // DataDir of the file
    #[serde(rename = "dd")]
    pub data_dir: String,

    // Indicates if this object is still in V1 format.
    #[serde(rename = "v1")]
    pub xlv1: bool,

    // Date and time when the file was last modified, if Deleted
    // is 'true' this value represents when while was deleted.
    #[serde(rename = "mt")]
    pub mod_time: Timestamp,

    // Total file size.
    #[serde(rename = "sz")]
    pub size: i64,

    // File mode bits.
    #[serde(rename = "m")]
    pub mode: u32,

    // WrittenByVersion is the unix time stamp of the s3.lite
    // version that created this version of the object.
    #[serde(rename = "wv")]
    pub written_by_version: u64,

    // File metadata
    #[serde(rename = "meta")]
    pub metadata: HashMap<String, String>,

    // All the parts per object.
    #[serde(rename = "parts")]
    pub parts: Vec<ObjectPartInfo>,

    // Erasure info for all objects.
    #[serde(rename = "ei")]
    pub erasure: ErasureInfo,

    #[serde(rename = "md")]
    pub mark_deleted: bool, // mark this version as deleted
    #[serde(rename = "rs")]
    pub replication_state: ReplicationState, // Internal replication state to be passed back in ObjectInfo

    #[serde(rename = "d")]
    pub data: Option<Vec<u8>>, // optionally carries object data (allownil)

    #[serde(rename = "nv")]
    pub num_versions: isize,
    #[serde(rename = "smt")]
    pub successor_mod_time: Timestamp,

    #[serde(rename = "fr")]
    pub fresh: bool, // indicates this is a first time call to write FileInfo.

    // Position of this version or object in a multi-object delete call,
    // no other caller must set this value other than multi-object delete call.
    // usage in other calls in undefined please avoid.
    #[serde(rename = "i")]
    pub idx: isize,

    // Combined checksum when object was uploaded.
    #[serde(rename = "cs")]
    pub checksum: Option<Vec<u8>>, // allownil

    // Versioned - indicates if this file is versioned or not.
    #[serde(rename = "vs")]
    pub versioned: bool,
}

impl FileInfo {
// ShallowCopy - copies minimal information for READ MRF checks.
    pub fn shallow_copy(&self) -> FileInfo {
        let mut n = FileInfo::default();
        n.volume = self.volume.clone();
        n.name = self.name.clone();
        n.version_id = self.version_id.clone();
        n.deleted = self.deleted;
        n.erasure = self.erasure.clone();
        n
    }

// WriteQuorum returns expected write quorum for this FileInfo
    pub fn write_quorum(&self, dquorum: isize) -> isize {
        if self.deleted {
            return dquorum;
        }
        let mut quorum = self.erasure.data_blocks as isize;
        if self.erasure.data_blocks == self.erasure.parity_blocks {
            quorum += 1;
        }
        quorum
    }

// ReadQuorum returns expected read quorum for this FileInfo
    pub fn read_quorum(&self, dquorum: isize) -> isize {
        if self.deleted {
            return dquorum;
        }
        self.erasure.data_blocks as isize
    }

// Equals checks if fi(FileInfo) matches ofi(FileInfo)
    pub fn equals(&self, ofi: &FileInfo) -> bool {
        let (typ1, ok1) = crypto::is_encrypted(&self.metadata);
        let (typ2, ok2) = crypto::is_encrypted(&ofi.metadata);
        if ok1 != ok2 {
            return false;
        }
        if typ1.map(s3lite_crypto::internal::crypto::Type::string) != typ2.map(s3lite_crypto::internal::crypto::Type::string) {
            return false;
        }
        if self.is_compressed() != ofi.is_compressed() {
            return false;
        }
        if !self.transition_info_equals(ofi) {
            return false;
        }
        if self.mod_time != ofi.mod_time {
            return false;
        }
        self.erasure.equal(&ofi.erasure)
    }

// IsCompressed returns true if the object is marked as compressed.
    pub fn is_compressed(&self) -> bool {
        self.metadata.contains_key(&format!("{}{}", RESERVED_METADATA_PREFIX, "compression"))
    }

// InlineData returns true if object contents are inlined alongside its metadata.
    pub fn inline_data(&self) -> bool {
        let ok = self.metadata.contains_key(&format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, "inline-data"));
        // Earlier s3.lite versions didn't reset "x-minio-internal-inline-data"
        // from fi.Metadata when the object was tiered. So, tiered objects
        // would return true for InlineData() in these versions even though the
        // object isn't inlined in xl.meta
        ok && !self.is_remote()
    }

// SetInlineData marks object (version) as inline.
    pub fn set_inline_data(&mut self) {
        self.metadata.insert(format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, "inline-data"), "true".to_string());
    }
}
