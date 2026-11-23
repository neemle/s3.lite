use crate::cmd::object_api_datatypes::zero_i64::is_zero_i64;
use serde::{Deserialize, Serialize};
use crate::cmd::object_api_datatypes::ObjectAttributesChecksum;
use crate::cmd::object_api_datatypes::ObjectAttributesParts;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename = "getObjectAttributesResponse")]
pub struct GetObjectAttributesResponse {
    #[serde(rename = "ETag")]
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub e_tag: String,
    #[serde(rename = "Checksum")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checksum: Option<ObjectAttributesChecksum>,
    #[serde(rename = "ObjectParts")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object_parts: Option<ObjectAttributesParts>,
    #[serde(rename = "StorageClass")]
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub storage_class: String,
    #[serde(rename = "ObjectSize")]
    #[serde(default, skip_serializing_if = "is_zero_i64")]
    pub object_size: i64,
}
