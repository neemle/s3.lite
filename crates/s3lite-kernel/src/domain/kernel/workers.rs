//! pkg shim `workers` (owner: G5) -- pkg/workers
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::prelude::Result;

#[cfg(test)]
#[path = "workers_regression_tests.rs"]
mod regression_tests;

/// Workers provides a bounded pool of "tickets": Take() blocks until a ticket is
/// available, Give() returns it, Wait() blocks until every ticket was returned.
pub struct Workers {
    sem: tokio::sync::Semaphore,
    size: usize,
}

impl std::fmt::Debug for Workers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Workers{{size: {}}}", self.size)
    }
}

/// New - returns a new Workers with a given number of tickets. Accepts any integer type within the
/// semaphore's permit range.
pub fn new<N: TryInto<i64>>(n: N) -> Result<Workers> {
    let n = n.try_into()
        .ok()
        .filter(|count| *count > 0)
        .ok_or_else(|| anyhow!("n must be > 0"))?;
    let maximum = tokio::sync::Semaphore::MAX_PERMITS;
    let count = usize::try_from(n)
        .ok()
        .filter(|count| *count <= maximum)
        .ok_or_else(|| anyhow!("n must be <= {maximum}"))?;
    Ok(sized(count))
}

/// A Workers with the given number of tickets, at least one: for the callers whose count cannot be below one.
pub fn sized(count: usize) -> Workers {
    let size = count.max(1);
    Workers { sem: tokio::sync::Semaphore::new(size), size }
}

impl Workers {
    /// Take a worker ticket, waits until a ticket becomes available.
    pub async fn take(&self) {
        // the semaphore is never closed, so acquiring cannot fail
        let _ = self.sem.acquire().await.map(tokio::sync::SemaphorePermit::forget);
    }

    /// Give a worker ticket back.
    pub fn give(&self) {
        if self.sem.available_permits() >= self.size {
            panic!("Wait and Give mismatch");
        }
        self.sem.add_permits(1);
    }

    /// Wait for all workers to retire (all tickets returned).
    ///
    /// The reference's Wait only watches the ticket count: it never takes tickets, so Take() callers that are still
    /// running (a lister that calls Take() for every entry while the owner already sits in Wait()) are not queued
    /// behind it. A fair `acquire_many(size)` would park those Take() calls behind the waiter, which in turn waits for
    /// the lister that is blocked in Take(): a deadlock (decommission / rebalance walks stalled with it).
    pub async fn wait(&self) {
        while self.sem.available_permits() < self.size {
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
        }
    }

    /// Try to take a ticket without blocking.
    pub fn try_take(&self) -> bool {
        match self.sem.try_acquire() {
            Ok(permit) => {
                permit.forget();
                true
            }
            Err(_) => false,
        }
    }

    pub fn size(&self) -> usize {
        self.size
    }
}
