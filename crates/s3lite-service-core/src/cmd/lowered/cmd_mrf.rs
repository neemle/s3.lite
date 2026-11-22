//! Items lowered out of `cmd/mrf` so that the crates form a DAG (services split, phase A).

use serde::Deserialize;
use serde::Serialize;
use s3lite_time::Timestamp;

/// PartialOperation is a successful upload/delete of an object
/// but not written in all disks (having quorum)
// msgp codegen (mrf_gen.go) replaced by serde derive.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PartialOperation {
    #[serde(rename = "Bucket")]
    pub bucket: String,
    #[serde(rename = "Object")]
    pub object: String,
    #[serde(rename = "VersionID")]
    pub version_id: String,
    // TODO(port): msgp `bin` encoding of []byte (needs serde_bytes)
    #[serde(rename = "Versions")]
    pub versions: Vec<u8>,
    #[serde(rename = "SetIndex")]
    pub set_index: isize,
    #[serde(rename = "PoolIndex")]
    pub pool_index: isize,
    #[serde(rename = "Queued")]
    pub queued: Timestamp,
    #[serde(rename = "BitrotScan")]
    pub bitrot_scan: bool,
}
