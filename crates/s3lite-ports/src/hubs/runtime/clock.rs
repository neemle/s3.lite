use s3lite_time::Timestamp;
use std::sync::Arc;
use std::time::Instant;

/// What time it is: the wall clock (stamps on objects and records) and the monotonic clock (durations).
pub trait Clock: Send + Sync {
    fn now(&self) -> Timestamp;
    fn monotonic(&self) -> Instant;
}
