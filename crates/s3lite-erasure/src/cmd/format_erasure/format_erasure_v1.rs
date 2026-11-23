use s3lite_types::domain::types::format_meta::FormatMetaV1;
use serde::{Deserialize, Serialize};
use crate::cmd::format_erasure::FormatErasureV1Erasure;

// Represents the V1 backend disk structure version
// under `.minio.sys` and actual data namespace.
// formatErasureV1 - structure holds format config version '1'.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename = "formatErasureV1")]
pub(crate) struct FormatErasureV1 {
    #[serde(flatten)]
    pub format_meta_v1: FormatMetaV1,
    #[serde(rename = "xl", default)]
    pub erasure: FormatErasureV1Erasure, // Erasure field holds xl format.
}
