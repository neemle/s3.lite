use crate::{BatchCounts, DeleteAllError};
use crate::prelude::Error;
use crate::batch_expire::parse_tag::{errors_is, is_err_object_locked};

/// What the failure of one attempt to purge all versions of a key leaves to do.
pub(super) enum PurgeStep {
    /// Nothing more: the key is expired, or left as it is.
    Done,
    /// The purge stopped at its budget after it removed versions: continue without spending an attempt.
    Progress,
    /// The attempt failed: try again.
    Retry,
}

impl PurgeStep {
pub(super) fn after_failure(error: &Error, progressed: bool, counts: &mut BatchCounts) -> PurgeStep {
        // Changed since the walk matched it: not expired.
        if errors_is(error, &DeleteAllError::DeleteAllChanged) {
            return PurgeStep::Done;
        }
        if is_err_object_locked(error) || errors_is(error, &DeleteAllError::DeleteAllTiered) {
            // Refused as a whole: nothing removed, not retried and not a
            // failure. A later run of the job checks the key again.
            counts.keys_refused += 1;
            return PurgeStep::Done;
        }
        if progressed && errors_is(error, &DeleteAllError::DeleteAllBudget) {
            return PurgeStep::Progress;
        }
        PurgeStep::Retry
    }
}

#[cfg(test)]
#[path = "purge_step_tests.rs"]
mod purge_step_tests;
