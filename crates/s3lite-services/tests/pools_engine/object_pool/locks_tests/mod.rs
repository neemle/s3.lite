//! The acquisition of several locks (in order, transactionally, with the waits and retries between attempts) over locks
//! that follow a script, the contexts of a lock request, and the bulk delete of a pool whose sets keep separate locks.

mod constants;
mod step;
mod script;
mod scripted_lock;
mod lock_that;
mod sets_delete;
mod acquired;

use constants::{BUCKET};
use step::{Step};
use script::{Script};
use scripted_lock::{ScriptedLock};
use lock_that::{all_in_millis, request, timed_out};
use acquired::{Acquired};
