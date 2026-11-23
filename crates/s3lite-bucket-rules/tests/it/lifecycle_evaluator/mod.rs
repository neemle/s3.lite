//! The multi-version evaluator (locks, replication, delete-all) and the choice between several due events.

mod versions_locked;
mod transitions_due;
mod constants;

use versions_locked::{latest, lifecycle, noncurrent, rule, upcoming};
use constants::{ARN, NOW};
