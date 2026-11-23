use serde::Deserialize;

/// ScanRange represents the ScanRange parameter as the request spells it.
#[derive(Default, Clone, Deserialize)]
pub(crate) struct ScanRangeArgs {
    /// Start is the byte offset to read from (from the start of the file).
    #[serde(rename = "Start", default)]
    pub start: Option<u64>,
    /// End is the offset of the last byte that should be returned when Start
    /// is set, otherwise it is the offset from EOF to start reading.
    #[serde(rename = "End", default)]
    pub end: Option<u64>,
}
