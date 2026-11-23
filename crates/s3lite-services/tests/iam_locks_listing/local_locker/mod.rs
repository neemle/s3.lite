//! The node-local lock table: grants, refusals, unlocks, refresh, forced unlocks, expiry, the bounded wait for a
//! listing recovery and the queue limit.

mod lock_resource;
mod writer_listing;

use lock_resource::locker;
