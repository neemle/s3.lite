use crate::prelude::*;
use crate::*;
use crate::ErasureObjects;

// The namespace read lock of an object read. It is released as soon as the metadata is verified
// when the data is already in memory, otherwise it is handed over to the reader and released on close.
pub(super) struct ReadLockHold {
    pub(super) unlock: Option<Box<dyn FnOnce() + Send + Sync>>,
}

impl ReadLockHold {
pub(super) async fn acquire(objects: &ErasureObjects, object: ObjectRef<'_>, options: &ObjectOptions) -> Result<Self> {
        if options.no_lock {
            return Ok(ReadLockHold { unlock: None });
        }
        let lock = objects.new_ns_lock(object.bucket, object.object);
        let lock_context = lock.get_r_lock(&GLOBAL_CONTEXT, &objects.deps.operation_timeout).await?;
        Ok(ReadLockHold { unlock: Some(Box::new(move || lock.r_unlock(lock_context))) })
    }

// The cleanup that releases the lock, for the reader to run when it is closed.
    pub(super) fn hand_over(&mut self) -> Vec<Box<dyn FnOnce() + Send>> {
        self.unlock.take().into_iter().map(|unlock| -> Box<dyn FnOnce() + Send> { unlock }).collect()
    }

pub(super) fn release(&mut self) {
        if let Some(unlock) = self.unlock.take() {
            unlock();
        }
    }
}
