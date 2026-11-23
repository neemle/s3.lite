use crate::prelude::*;

// nsLockTryTimeout bounds each wait for a lock while holding another.
pub const NS_LOCK_TRY_TIMEOUT: Duration = Duration::from_secs(2);

// nsLockRetryWait is the longest random pause before a new attempt.
pub const NS_LOCK_RETRY_WAIT: Duration = Duration::from_millis(250);

// deleteSetGroupsDefault bounds how many sets a bulk delete of one pool works
// on at once; a test can lower it through deleteSetGroupsLimit.
pub const DELETE_SET_GROUPS_DEFAULT: i32 = 16;
