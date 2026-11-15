//! PORT OF go-src/internal/logger/target/loggertypes/types.go (43 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// TargetType indicates type of the target e.g. console, http, kafka
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct TargetType(pub u8);

//go:generate stringer -type=TargetType -trimprefix=Target $GOFILE

// Constants for target types
// _ TargetType = iota
pub const TargetConsole: TargetType = TargetType(1);
pub const TargetHTTP: TargetType = TargetType(2);
pub const TargetKafka: TargetType = TargetType(3);

// TargetStats contains statistics for a target.
#[derive(Debug, Clone, Default)]
pub struct TargetStats {
    // QueueLength is the queue length if any messages are queued.
    pub QueueLength: isize,

    // TotalMessages is the total number of messages sent in the lifetime of the target
    pub TotalMessages: i64,

    // FailedMessages should log message count that failed to send.
    pub FailedMessages: i64,
}
