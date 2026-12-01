//! The worker pool a batch job runs with when its own environment names no count.
#![warn(unused_must_use)]

// Half the CPUs of the host, and never below one: workers::new refuses a pool without a ticket, so the
// plain half of a one-CPU host (0) made every expire, key rotation and replication job of that host fail
// before it read a single object.
pub(crate) fn default_worker_count(cpu_count: usize) -> usize {
    (cpu_count / 2).max(1)
}

// The same default read of the host this server runs on.
pub(crate) fn host_default_worker_count() -> usize {
    default_worker_count(std::thread::available_parallelism().map_or(1, std::num::NonZero::get))
}

#[cfg(test)]
#[path = "batch_workers_tests.rs"]
mod batch_workers_tests;