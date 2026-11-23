//! A pool that is decommissioned hands its versions to the other pool and drops its own copies, also of versions that
//! the other pool holds already, and versions that a lifecycle rule expires are expired, not moved.

mod constants;
mod version_that;
mod version_that_is_moved_or_expired;

