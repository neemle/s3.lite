use std::sync::atomic::Ordering;
use crate::local_locker::wait_queue::WaitQueue;

/// A place in the queue; the request leaves it when the ticket is dropped.
pub struct QueueTicket<'a> {
    pub queue: &'a WaitQueue,
}

impl Drop for QueueTicket<'_> {
    fn drop(&mut self) {
        self.queue.queued.fetch_sub(1, Ordering::SeqCst);
    }
}
