use s3lite_time::Timestamp;
use std::sync::Arc;
use std::time::Instant;
use crate::hubs::runtime::clock::Clock;

/// The clock of the system.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        Timestamp::now()
    }
    fn monotonic(&self) -> Instant {
        Instant::now()
    }
}
