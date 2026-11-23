use crate::prelude::*;
use rand::{RngExt, SeedableRng};
use std::time::Duration;

// The randomized wait between two periodic refreshes: each server independently picks a (uniformly distributed)
// random time in an interval of size = baseInterval.
//
// For example:
//
//    - if baseInterval=10s, then 5s <= wait < 15s
//
//    - if baseInterval=10m, then 5m <= wait < 15m
pub(super) struct RefreshSchedule {
    pub(super) rng: rand::rngs::StdRng,
    pub(super) base_interval: Duration,
}

impl RefreshSchedule {
    pub(super) fn new(base_interval: Duration) -> Self {
        let seed = SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() as u64;
        Self { rng: rand::rngs::StdRng::seed_from_u64(seed), base_interval }
    }

    pub(super) fn next_wait(&mut self) -> Duration {
        // Calculate a random value such that 0 <= value < baseInterval
        let random_part = Duration::from_secs_f64(self.rng.random::<f64>() * self.base_interval.as_secs_f64());
        self.base_interval / 2 + random_part
    }
}
