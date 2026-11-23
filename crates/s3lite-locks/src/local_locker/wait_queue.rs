use std::sync::atomic::{AtomicI32, Ordering};
use crate::local_locker::constants::LOCK_MUTEX_WAIT_LIMIT;
use crate::local_locker::queue_ticket::QueueTicket;

/// The requests queued for the lock mutex. A request that finds more than `LOCK_MUTEX_WAIT_LIMIT` queued is refused
/// at once, so a burst cannot pile up behind the mutex.
#[derive(Default)]
pub struct WaitQueue {
    pub queued: AtomicI32,
}

impl WaitQueue {
/// Joins the queue.
    pub fn enter(&self) -> QueueTicket<'_> {
        self.queued.fetch_add(1, Ordering::SeqCst);
        QueueTicket { queue: self }
    }

/// The number of requests in the queue.
    pub fn queued(&self) -> i32 {
        self.queued.load(Ordering::SeqCst)
    }

/// True when the queue is longer than the limit.
    pub fn is_overloaded(&self) -> bool {
        self.queued() > LOCK_MUTEX_WAIT_LIMIT
    }
}
