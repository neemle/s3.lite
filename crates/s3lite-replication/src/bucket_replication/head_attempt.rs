use crate::*;
use crate::prelude::*;

/// The outcome of the read of one target.
pub(super) enum HeadAttempt {
    Found(Arc<TargetClient>, ObjectInfo),
    InvalidRange(Arc<Error>),
    Failed(Arc<Error>),
    Skipped,
}
