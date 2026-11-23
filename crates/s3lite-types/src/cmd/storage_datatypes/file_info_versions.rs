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
use crate::cmd::storage_datatypes::file_info::FileInfo;

impl FileInfoVersions {

}

// FileInfoVersions represent a list of versions for a given file.
// The above means that any added/deleted fields are incompatible.
//
// The above means that any added/deleted fields are incompatible.
//
//msgp:tuple FileInfoVersions
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct FileInfoVersions {
    // Name of the volume.
    #[serde(rename = "v", default, skip_serializing_if = "String::is_empty")]
    pub volume: String,

    // Name of the file.
    #[serde(rename = "n", default, skip_serializing_if = "String::is_empty")]
    pub name: String,

    // Represents the latest mod time of the
    // latest version.
    #[serde(rename = "lm")]
    pub latest_mod_time: Timestamp,

    #[serde(rename = "vs")]
    pub versions: Vec<FileInfo>,
    #[serde(rename = "fvs")]
    pub free_versions: Vec<FileInfo>,
}

impl FileInfoVersions {
// findVersionIndex will return the version index where the version
    // was found. Returns -1 if not found.
    pub fn find_version_index(&self, version: &str) -> isize {
        if version == "" {
            return -1;
        }
        // The null version is stored with an empty version id.
        let wanted = if version == NULL_VERSION_ID { "" } else { version };
        self.versions.iter().position(|ver| ver.version_id == wanted).map_or(-1, |i| i as isize)
    }
}
