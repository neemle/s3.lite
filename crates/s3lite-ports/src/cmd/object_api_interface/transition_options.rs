use s3lite_time::Timestamp;
use crate::cmd::engine_vocab::RestoreOwner;
use s3lite_types::cmd::restore_attempt::RestoreAttempt;
use s3lite_types::reloc::ilm::RestoreObjectRequest;
use std::sync::Arc;

// TransitionOptions represents object options for transition ObjectLayer operation
#[derive(Clone, Default)]
pub struct TransitionOptions {
    pub status: String,
    pub tier: String,
    pub e_tag: String,
    pub restore_request: Option<Arc<RestoreObjectRequest>>,
    pub restore_expiry: Timestamp,
    pub expire_restored: bool,

    // attempt is the native restore a call belongs to: the attempt that
    // POST marked on the version, see restoreRequest.
    pub attempt: Option<Arc<RestoreAttempt>>,
    // owner is the restore lock of the version, which POST hands to the
    // worker that runs attempt, see erasureServerPools.RestoreTransitionedObject.
    pub owner: Option<Arc<RestoreOwner>>,
    // restoreDate is the request date POST recorded with attempt.
    pub restore_date: String,
}
