use crate::cmd::engine_vocab::ObjectLockState;
use serde::{Deserialize, Serialize};

// ExpirationOptions represents object options for object expiration at objectLayer.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct ExpirationOptions {
    #[serde(rename = "Expire")]
    pub expire: bool,
    // CheckedAllPools: the expiry was checked with the versions of the
    // object in all pools (checkExpiryAllPools). A set does not check it
    // again with the versions it holds alone.
    #[serde(rename = "CheckedAllPools")]
    pub checked_all_pools: bool,
    // ApprovedProtection: the Object Lock state of the version with which
    // the check approved its expiry. The set compares it with the state it
    // reads (checkedExpiryRefused). In memory only.
    #[serde(skip)]
    pub approved_protection: ObjectLockState,
}
