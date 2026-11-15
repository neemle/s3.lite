//! PORT OF go-src/internal/dsync/lock-args.go (58 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

//go:generate msgp -file $GOFILE

// LockArgs is minimal required values for any dsync compatible lock operation.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LockArgs {
    // Unique ID of lock/unlock request.
    pub UID: String,

    // Resources contains single or multiple entries to be locked/unlocked.
    pub Resources: Vec<String>,

    // Owner represents unique ID for this instance, an owner who originally requested
    // the locked resource, useful primarily in figuring out stale locks.
    pub Owner: String,

    // Source contains the line number, function and file name of the code
    // on the client node that requested the lock.
    // Go: `msgp:"omitempty"` is NOT the msgp tag (that is `msg:"..."`), so the Go encoder always writes all five keys,
    // an empty Source as "" and a nil Quorum as nil (captured from a live Go node): same here, byte for byte.
    #[serde(default)]
    pub Source: String,

    // Quorum represents the expected quorum for this lock type.
    #[serde(default)]
    pub Quorum: Option<i64>,
}

// ResponseCode is the response code for a locking request.
pub type ResponseCode = u8;

// Response codes for a locking request.
pub const RespOK: ResponseCode = 0;
pub const RespLockConflict: ResponseCode = 1;
pub const RespLockNotInitialized: ResponseCode = 2;
pub const RespLockNotFound: ResponseCode = 3;
pub const RespErr: ResponseCode = 4;

// LockResp is a locking request response.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LockResp {
    pub Code: ResponseCode,
    pub Err: String,
}
