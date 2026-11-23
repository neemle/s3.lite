use serde::{Deserialize, Serialize};

// ObjectVersion object version key/versionId
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ObjectVersion {
    #[serde(rename = "ObjectName")]
    pub object_name: String,
    #[serde(rename = "VersionId", default, skip_serializing_if = "String::is_empty")]
    pub version_id: String,
}
