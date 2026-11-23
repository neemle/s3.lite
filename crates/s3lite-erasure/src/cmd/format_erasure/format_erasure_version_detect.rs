use serde::{Deserialize, Serialize};
use crate::cmd::format_erasure::FormatErasureVersionDetectErasure;

// Used to detect the version of "xl" format.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename = "formatErasureVersionDetect")]
pub(crate) struct FormatErasureVersionDetect {
    #[serde(rename = "xl", default)]
    pub erasure: FormatErasureVersionDetectErasure,
}
