//! Healing tracker of a replaced drive: the persisted heal progress that `StorageAPI::Healing` returns. The struct
//! and its pure accessors live in the ports crate because the `StorageAPI` port names it (and it holds an
//! `Arc<dyn StorageAPI>`); the parts that publish to the process-wide heal state (`update`, `save`) stay in the root
//! crate as the extension trait `healingTrackerPersist`.

#![warn(unused_must_use)]

mod constants;
mod healing_tracker;
mod healing_tracker_init;
mod healing_tracker_update_prepare;

pub use constants::HEALING_TRACKER_FILENAME;
pub use healing_tracker::HealingTracker;
pub use healing_tracker_init::{init_healing_tracker, load_healing_tracker, new_healing_tracker};

#[cfg(test)]
mod healing_tracker_tests;
#[cfg(test)]
pub(crate) mod original_records_tests;
