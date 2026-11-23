use serde::{Deserialize, Serialize};
use crate::reloc::usage_cache::DATA_USAGE_BUCKET_LEN_V1;

// sizeHistogramV1 is size histogram V1, which has fewer intervals esp. between
// 1024B and 1MiB.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename = "sizeHistogramV1")]
pub(crate) struct SizeHistogramV1(pub [u64; DATA_USAGE_BUCKET_LEN_V1]);

impl Default for SizeHistogramV1 {
    fn default() -> Self {
        SizeHistogramV1([0u64; DATA_USAGE_BUCKET_LEN_V1])
    }
}
