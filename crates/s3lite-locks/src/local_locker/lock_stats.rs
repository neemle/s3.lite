use serde::{Deserialize, Serialize};
use s3lite_time::Timestamp;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "lockStats")]
pub struct LockStats {
    #[serde(rename = "Total")]
    pub total: i64,
    #[serde(rename = "Writes")]
    pub writes: i64,
    #[serde(rename = "Reads")]
    pub reads: i64,
    #[serde(rename = "LockQueue")]
    pub lock_queue: i64,
    #[serde(rename = "LocksAbandoned")]
    pub locks_abandoned: i64,
    #[serde(rename = "LastCleanup")]
    pub last_cleanup: Option<Timestamp>,
}
