use crate::prelude::*;
use std::sync::atomic::{AtomicBool, Ordering};

// Sets the flag when dropped: the caller of listAndSave has returned and no longer reads the output channel.
pub struct ReturnedFlag(pub(super) Arc<AtomicBool>);

impl Drop for ReturnedFlag {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}
