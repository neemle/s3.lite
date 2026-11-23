//! The wrapper around a drive: per-call metrics, the write and delete counters, calls made from inside a call, the
//! deadline of a call and the calls that do not reach the drive at all.

mod drive_info;
mod call_counted;
mod slow_meta;
mod reentrant;

use slow_meta::{SlowMeta};
use reentrant::{Reentrant};
