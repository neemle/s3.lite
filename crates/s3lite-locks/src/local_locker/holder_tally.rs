use crate::local_locker::lock_requester_info::LockRequesterInfo;

// The readers and writers that survived an expiry pass.
#[derive(Default)]
pub struct HolderTally {
    pub readers: i32,
    pub writers: i32,
}

impl HolderTally {
pub fn count(&mut self, holder: &LockRequesterInfo) {
        if holder.writer {
            self.writers += 1;
        } else {
            self.readers += 1;
        }
    }
}
