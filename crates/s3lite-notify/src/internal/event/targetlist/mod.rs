//! PORT OF go-src/internal/event/targetlist.go (396 lines)

#![warn(unused_must_use)]

mod constants;
mod event_target;
mod target_store;
mod stats;
mod target_stat;
mod target_list;
mod target_stat_snapshot;
mod async_event;
mod log_target;

pub(crate) use constants::{LOG_SUBSYS, MAX_CONCURRENT_ASYNC_SEND};
pub use event_target::EventTarget;
pub use event_target::EventTarget as Target;
pub use target_store::TargetStore;
pub use stats::Stats;
pub use target_stat::TargetStat;
pub use target_list::TargetList;
pub(crate) use target_stat_snapshot::TargetStatSnapshot;
pub(crate) use async_event::AsyncEvent;
pub use log_target::new_target_list;

use log_target::{log_target_error, run_send_worker};
