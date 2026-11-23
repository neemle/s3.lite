//! PORT OF go-src/internal/dsync/lock-args.go (58 lines)
#![warn(unused_must_use)]
use serde::{Deserialize, Serialize};

//go:generate msgp -file $GOFILE

// LockArgs is minimal required values for any dsync compatible lock operation.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LockArgs {
    // Unique ID of lock/unlock request.
    #[serde(rename = "UID")]
    pub uid: String,

    // Resources contains single or multiple entries to be locked/unlocked.
    #[serde(rename = "Resources")]
    pub resources: Vec<String>,

    // Owner represents unique ID for this instance, an owner who originally requested
    // the locked resource, useful primarily in figuring out stale locks.
    #[serde(rename = "Owner")]
    pub owner: String,

    // Source contains the line number, function and file name of the code
    // on the client node that requested the lock.
    // Go: `msgp:"omitempty"` is NOT the msgp tag (that is `msg:"..."`), so the Go encoder always writes all five keys,
    // an empty Source as "" and a nil Quorum as nil (captured from a live Go node): same here, byte for byte.
    #[serde(rename = "Source")]
    #[serde(default)]
    pub source: String,

    // Quorum represents the expected quorum for this lock type.
    #[serde(rename = "Quorum")]
    #[serde(default)]
    pub quorum: Option<i64>,
}

// ResponseCode is the response code for a locking request.
pub(crate) type ResponseCode = u8;

// Response codes for a locking request.
pub const RESP_OK: ResponseCode = 0;
pub const RESP_LOCK_CONFLICT: ResponseCode = 1;
pub const RESP_LOCK_NOT_INITIALIZED: ResponseCode = 2;
pub const RESP_LOCK_NOT_FOUND: ResponseCode = 3;
pub const RESP_ERR: ResponseCode = 4;

// LockResp is a locking request response.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LockResp {
    #[serde(rename = "Code")]
    pub code: ResponseCode,
    #[serde(rename = "Err")]
    pub err: String,
}
