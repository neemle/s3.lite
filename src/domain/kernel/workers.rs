//! silo-pkg shim `workers` (owner: G5) -- github.com/pgsty/silo-pkg/v3/workers
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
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
        Err(_) => return Err(anyhow!("Invalid number of workers")),
    };
    if n < 1 {
        return Err(anyhow!("Invalid number of workers"));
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
    pub async fn Wait(&self) {
        match self.sem.acquire_many(self.size as u32).await {
            Ok(p) => drop(p),
            Err(_) => {}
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
