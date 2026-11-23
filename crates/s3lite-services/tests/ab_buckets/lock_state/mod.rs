//! The Object Lock state of a version across copies and replicas: which copy of a version wins, how a replicated update is
//! ordered against what is stored, and what an update may never weaken.

mod an_then;
mod lock_stored;
mod constants;
mod seen;

use an_then::{fields, metadata_of, moment, state};
use constants::{FUTURE, LATER_FUTURE, PAST, STAMP_NEW, STAMP_OLD};
use seen::{Seen};
