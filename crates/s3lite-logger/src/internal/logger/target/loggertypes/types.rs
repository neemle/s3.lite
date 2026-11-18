//! PORT OF go-src/internal/logger/target/loggertypes/types.go (43 lines)
#![warn(unused_must_use)]

// TargetType indicates type of the target e.g. console, http, kafka
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct TargetType(pub u8);

//go:generate stringer -type=TargetType -trimprefix=Target $GOFILE

// Constants for target types
// _ TargetType = iota
pub const TARGET_CONSOLE: TargetType = TargetType(1);
pub const TARGET_HTTP: TargetType = TargetType(2);
pub const TARGET_KAFKA: TargetType = TargetType(3);

// TargetStats contains statistics for a target.
#[derive(Debug, Clone, Default)]
pub struct TargetStats {
    // QueueLength is the queue length if any messages are queued.
    pub queue_length: isize,

    // TotalMessages is the total number of messages sent in the lifetime of the target
    pub total_messages: i64,

    // FailedMessages should log message count that failed to send.
    pub failed_messages: i64,
}
