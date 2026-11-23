use s3lite_types::cmd::DiskInfo;
use s3lite_types::domain::types::format_meta::FormatMetaV1;
use serde::{Deserialize, Serialize};
use crate::cmd::format_erasure::FormatErasureV3Erasure;

// formatErasureV3 struct is same as formatErasureV2 struct except that formatErasureV3.Erasure.Version is "3" indicating
// the simplified multipart backend which is a flat hierarchy now.
// In .minio.sys/multipart we have:
// sha256(bucket/object)/uploadID/[xl.meta, part.1, part.2 ....]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "formatErasureV3")]
pub struct FormatErasureV3 {
    #[serde(flatten)]
    pub format_meta_v1: FormatMetaV1,
    #[serde(rename = "xl", default)]
    pub erasure: FormatErasureV3Erasure,
    #[serde(skip)]
    pub info: DiskInfo,
}

impl FormatErasureV3 {
pub fn drives(&self) -> usize {
        self.erasure.sets.iter().map(Vec::len).sum()
    }

/// A copy of the format without the drive info (which is not part of `format.json`).
    pub fn duplicate(&self) -> FormatErasureV3 {
        FormatErasureV3 { info: DiskInfo::default(), ..self.clone() }
    }
}
