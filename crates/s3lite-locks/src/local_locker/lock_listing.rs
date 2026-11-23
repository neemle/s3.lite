use s3lite_kernel::domain::kernel::miscutil::utc_now;
use crate::local_locker::lock_requester_info::LockRequesterInfo;

// isWriteLock returns whether the lock is a write or read lock.
pub fn is_write_lock(holders: &[LockRequesterInfo]) -> bool {
    holders.len() == 1 && holders[0].writer
}

pub fn now_nanos() -> i64 {
    utc_now().timestamp_nanos_opt().unwrap_or(0)
}

// isListingReadLock recognizes only the existing diagnostic source emitted by
// listingRLock. Unknown or changed source formats retain immediate rejection;
// Source is not a new wire contract or proof that the read will finish quickly.
// The holders are the entries of one resource, so there is at least one.
pub fn is_listing_read_lock(holders: &[LockRequesterInfo]) -> bool {
    holders.iter().all(is_listing_read_holder)
}

pub fn is_listing_read_holder(holder: &LockRequesterInfo) -> bool {
    const PREFIX: &str = "[metacache-server-pool.go:";
    const SUFFIX: &str = ":(*erasureServerPools).listingRLock()]";
    if holder.writer || holder.source.len() <= PREFIX.len() + SUFFIX.len() {
        return false;
    }
    let Some(line) = holder.source.strip_prefix(PREFIX).and_then(|rest| rest.strip_suffix(SUFFIX)) else {
        return false;
    };
    !line.starts_with('0') && line.chars().all(|digit| digit.is_ascii_digit())
}
