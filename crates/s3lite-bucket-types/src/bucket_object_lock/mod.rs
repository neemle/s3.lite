//! PORT OF go-src/cmd/bucket-object-lock.go (770 lines)

#![warn(unused_must_use)]

mod format_rfc3339;
mod replicated_object_lock;

pub use format_rfc3339::{format_rfc3339_nano, replica_stored_lock};
pub use replicated_object_lock::ReplicatedObjectLock;
pub use s3lite_ports::cmd::engine_vocab::ObjectLockState;
