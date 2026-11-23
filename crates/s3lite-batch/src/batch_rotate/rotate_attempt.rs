use crate::prelude::Error;

/// What one attempt to rotate an object leaves to do.
pub(super) enum RotateAttempt {
    Rotated,
    /// Left as it is: not retried and not a failure.
    Locked,
    /// Not done and not retried: the job is stopped, or its run ended. A later run rotates it.
    Abandoned,
    Failed(Error),
}
