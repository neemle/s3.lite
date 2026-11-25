//! s3lite-locks (rank R6): the lock table of a node, the namespace lock map and the shared leader lock.
//!
//! They live below the core because the process-state slots (`InfraState::lock_server`, `leader_lock`) hold them and the engine
//! crates take the slots; the code that wires them to the process (the lock REST client and server, the name of the node) stays in
//! the core and in `s3lite-api`.
#![warn(unused_must_use)]

/// The namespace the moved files name their siblings in (`crate::cmd::X`).
mod cmd {
    pub use crate::*;
}

/// The `internal` namespace of the moved files.
mod internal {
    pub use s3lite_dsync as dsync;
}

mod local_locker;
pub use local_locker::*;
mod local_locker_calls;
mod local_locker_gen;
pub use local_locker_gen::*;
mod local_locker_msgp;
pub use local_locker_msgp::*;
mod namespace_lock;
pub use namespace_lock::*;
mod namespace_lock_instances;
pub use namespace_lock_instances::*;
mod namespace_lock_rw;
pub use namespace_lock_rw::*;
mod namespace_lock_rw_local;
mod shared_lock;
pub use shared_lock::*;

#[cfg(test)]
mod namespace_locks_tests;

#[cfg(test)]
mod local_locker_tests;

#[cfg(test)]
mod object_stub_tests;

#[cfg(test)]
mod shared_lock_tests;

#[cfg(test)]
mod local_locker_limits_tests;

#[cfg(test)]
mod dist_lock_failure_tests;
