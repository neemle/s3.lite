use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};

// DeletedObjectInfo - container for list objects versions deleted objects.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DeletedObjectInfo {
    // Name of the bucket.
    #[serde(rename = "Bucket")]
    pub bucket: String,

    // Name of the object.
    #[serde(rename = "Name")]
    pub name: String,

    // Date and time when the object was last modified.
    #[serde(rename = "ModTime")]
    pub mod_time: Timestamp,

    // Version ID of this object.
    #[serde(rename = "VersionID")]
    pub version_id: String,

    // Indicates the deleted marker is latest
    #[serde(rename = "IsLatest")]
    pub is_latest: bool,
}
