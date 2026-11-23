use s3lite_types::domain::types::format_meta::FormatMetaV1;
use serde::{Deserialize, Serialize};
use crate::cmd::format_erasure::FormatErasureV2Erasure;

// Represents the V2 backend disk structure version
// under `.minio.sys` and actual data namespace.
// formatErasureV2 - structure holds format config version '2'.
// The V2 format to support "large bucket" support where a bucket
// can span multiple erasure sets.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename = "formatErasureV2")]
pub struct FormatErasureV2 {
    #[serde(flatten)]
    pub format_meta_v1: FormatMetaV1,
    #[serde(rename = "xl", default)]
    pub erasure: FormatErasureV2Erasure,
}
