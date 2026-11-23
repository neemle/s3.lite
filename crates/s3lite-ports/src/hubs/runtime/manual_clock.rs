use s3lite_time::Timestamp;
use std::sync::Arc;
use std::time::Instant;
use crate::hubs::runtime::clock::Clock;

/// A clock that stands still until a test moves it (deterministic time for the services that are handed a [`Clock`]).
#[derive(Debug)]
pub struct ManualClock {
    pub(super) wall: parking_lot::Mutex<Timestamp>,
    pub(super) base: Instant,
    pub(super) elapsed: parking_lot::Mutex<std::time::Duration>,
}

impl ManualClock {
/// A clock that reads `start` until it is advanced.
    pub fn at(start: Timestamp) -> Self {
        Self { wall: parking_lot::Mutex::new(start), base: Instant::now(), elapsed: parking_lot::Mutex::new(std::time::Duration::ZERO) }
    }

/// Moves both clocks forward.
    pub fn advance(&self, by: std::time::Duration) {
        let mut wall = self.wall.lock();
        *wall = Timestamp(wall.0 + chrono::Duration::from_std(by).expect("an advance that a timestamp can hold"));
        *self.elapsed.lock() += by;
    }
}

impl Clock for ManualClock {
    fn now(&self) -> Timestamp {
        *self.wall.lock()
    }
    fn monotonic(&self) -> Instant {
        self.base + *self.elapsed.lock()
    }
}
