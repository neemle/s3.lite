use crate::prelude::*;
use crate::restore_stage::restore_lock_fn::RestoreLockFn;
use crate::restore_stage::restore_placed_fn::RestorePlacedFn;

// restoreHooks tie a restore of one set to its caller.
#[derive(Clone)]
pub struct RestoreHooks {
    // lock takes the object lock O of the version, in the lock domain of the
    // object's writes, and returns its release.
    pub lock: RestoreLockFn,
    // placed tells, under O, whether the version still lives in this set.
    pub placed: RestorePlacedFn,
    // clear clears the attempt's ongoing marker after a failure that
    // published nothing, taking O itself, and retries in the background.
    pub clear: Arc<dyn Fn() + Send + Sync>,
}
