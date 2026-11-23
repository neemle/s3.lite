use crate::prelude::*;

// Why an attempt failed. The locks it took are released.
pub struct AttemptFailure {
    pub(super) err: Error,
    // The lock that timed out while others were held; it is waited for alone.
    pub(super) blocked: Option<usize>,
}
