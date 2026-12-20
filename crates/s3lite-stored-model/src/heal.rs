//! The progress of healing a replaced drive, as values no on-disk format owns.

use std::fmt;

/// A point in time as a record holds it: seconds since the Unix epoch and nanoseconds into the second. The default is
/// the zero time, the first instant of year 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoredInstant {
    pub seconds: i64,
    pub nanos: u32,
}

impl StoredInstant {
    /// Seconds between the Unix epoch and the zero time.
    pub const ZERO_SECONDS: i64 = -62_135_596_800;
}

impl Default for StoredInstant {
    fn default() -> Self {
        Self {
            seconds: Self::ZERO_SECONDS,
            nanos: 0,
        }
    }
}

/// What a drive that is being healed remembers of the work done, to resume it after a restart: where the drive
/// stands, the totals so far, the position of the walk and the figures from the start of the bucket being healed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HealProgress {
    pub drive_id: String,
    pub pool_index: i64,
    pub set_index: i64,
    pub drive_index: i64,
    pub path: String,
    pub endpoint: String,
    pub started: StoredInstant,
    pub last_update: StoredInstant,
    pub objects_total_count: u64,
    pub objects_total_size: u64,
    pub items_healed: u64,
    pub items_failed: u64,
    pub items_skipped: u64,
    pub bytes_done: u64,
    pub bytes_failed: u64,
    pub bytes_skipped: u64,
    /// The last bucket and object the walk reached.
    pub bucket: String,
    pub object: String,
    pub resume_items_healed: u64,
    pub resume_items_failed: u64,
    pub resume_items_skipped: u64,
    pub resume_bytes_done: u64,
    pub resume_bytes_failed: u64,
    pub resume_bytes_skipped: u64,
    pub queued_buckets: Vec<String>,
    pub healed_buckets: Vec<String>,
    /// The identifier of the healing operation that is current.
    pub heal_id: String,
    pub retry_attempts: u64,
    /// Healing is over, with errors or without.
    pub finished: bool,
}

/// Why a heal record could not be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HealRecordError {
    /// The record is damaged; the text says where.
    Unreadable(String),
    /// The record holds a time no calendar has.
    InvalidInstant(StoredInstant),
}

impl fmt::Display for HealRecordError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable(why) => formatter.write_str(why),
            Self::InvalidInstant(instant) => {
                write!(formatter, "invalid time: {} s {} ns", instant.seconds, instant.nanos)
            }
        }
    }
}

impl std::error::Error for HealRecordError {}
