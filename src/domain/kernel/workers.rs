//! silo-pkg shim `workers` (owner: G5) -- github.com/pgsty/silo-pkg/v3/workers
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use std::sync::atomic::{AtomicUsize, Ordering};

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

/// New - returns a new Workers with a given number of tickets.
/// Accepts any integer type (Go: int); a limit below 1 is an error.
pub fn New<N: TryInto<i64>>(n: N) -> Result<Workers> {
    let n: i64 = match n.try_into() {
        Ok(n) => n,
        Err(_) => return Err(anyhow!("n must be > 0")),
    };
    if n < 1 {
        return Err(anyhow!("n must be > 0"));
    }
    Ok(Workers { sem: tokio::sync::Semaphore::new(n as usize), size: n as usize })
}

impl Workers {
    /// Take a worker ticket, waits until a ticket becomes available.
    pub async fn Take(&self) {
        match self.sem.acquire().await {
            Ok(p) => p.forget(),
            Err(_) => {}
        }
    }

    /// Give a worker ticket back.
    pub fn Give(&self) {
        if self.sem.available_permits() >= self.size {
            panic!("Wait and Give mismatch");
        }
        self.sem.add_permits(1);
    }

    /// Wait for all workers to retire (all tickets returned).
    ///
    /// Go's Wait only watches the ticket count: it never takes tickets, so Take() callers that are still running
    /// (a lister that calls Take() for every entry while the owner already sits in Wait()) are not queued behind it.
    /// A fair `acquire_many(size)` would park those Take() calls behind the waiter, which in turn waits for the lister
    /// that is blocked in Take(): a deadlock (decommission / rebalance walks stalled with it).
    pub async fn Wait(&self) {
        while self.sem.available_permits() < self.size {
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
        }
    }

    /// Try to take a ticket without blocking.
    pub fn TryTake(&self) -> bool {
        match self.sem.try_acquire() {
            Ok(p) => {
                p.forget();
                true
            }
            Err(_) => false,
        }
    }

    pub fn Size(&self) -> usize {
        self.size
    }
}
