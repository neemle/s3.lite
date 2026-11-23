use crate::drwmutex::is_locked;

// Granted - represents a structure of a granted lock.
#[derive(Debug, Clone, Default)]
pub struct Granted {
    pub index: usize,
    pub lock_uid: String, // Locked if set with UID string, unlocked if empty
}

impl Granted {
pub fn is_locked(&self) -> bool {
        is_locked(&self.lock_uid)
    }
}
