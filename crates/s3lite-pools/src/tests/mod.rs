//! Tests of the services that need the internals of the crate: a real object layer on temporary drives.
pub(crate) mod object_pool;
pub(crate) mod pure_helpers;
pub(crate) mod log_wrappers;
// DEBT(DOS-102, stage 2): needs the replication service (crate s3lite-replication), which the core cannot build; port to the services test bed
#[cfg(any())]
pub(crate) mod replica_options;
pub(crate) mod shared_with_handlers;
