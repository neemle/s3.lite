use serde::{Deserialize, Serialize};
use crate::cmd::object_api_datatypes::ObjectAttributesPart;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename = "objectAttributesParts")]
pub struct ObjectAttributesParts {
    #[serde(rename = "IsTruncated")]
    pub is_truncated: bool,
    #[serde(rename = "MaxParts")]
    pub max_parts: i32,
    #[serde(rename = "NextPartNumberMarker")]
    pub next_part_number_marker: i32,
    #[serde(rename = "PartNumberMarker")]
    pub part_number_marker: i32,
    #[serde(rename = "PartsCount")]
    pub parts_count: i32,
    #[serde(rename = "Part")]
    pub parts: Vec<Box<ObjectAttributesPart>>,
}
