//! s3lite-replication (rank R7): Bucket replication: the replication pool and workers, targets, resync, MRF, replication statistics
//!
//! Peeled off the core by the hub-ports work (DOS-101..106): the stems moved here keep their Go-port layout and find the
//! names of the core `cmd` namespace through the environment below; the core reaches this crate only through the traits of
//! `s3lite-ports::hubs` (installed in the process state by the composition root).
#![warn(unused_must_use)]
#![recursion_limit = "256"]

// Name environment of the core `cmd` namespace.
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::prelude::Engine as _;
use s3lite_ports::prelude::Engine as _;
use s3lite_xl_storage::prelude::Engine as _;
use s3lite_erasure::prelude::Engine as _;
use s3lite_etcd::cmd::Engine as _;
use s3lite_types::reloc::replication::{OBJECT_LOCK_RETENTION_TIMESTAMP, TAGGING_TIMESTAMP};
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
pub use s3lite_service_core::cmd::*;
pub use s3lite_request_auth::signed_header_names;
pub use s3lite_heal::*;
pub use s3lite_ilm::*;
pub use s3lite_scanner::*;
use s3lite_service_core::cmd::replication_types::{ObjectRetentionGetter, ReplicationAction};
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;
use s3lite_iam::Engine as _;
use s3lite_service_core::prelude::Engine as _;
pub use s3lite_service_core::{admin_types, domain, envs, internal, pkg, ports, s3_client, sio, kms_go};
pub use s3lite_grid::{impl_round_tripper_inherent, impl_round_tripper_msgp, impl_round_tripper_serde};
pub use s3lite_replication_state::*;
pub(crate) mod prelude {
    pub use s3lite_service_core::prelude::*;
}
/// The old `crate::cmd::...` paths of the moved stems (the tests of the stems name them).
#[cfg(test)]
pub(crate) mod cmd {
    pub use super::*;
}

pub mod replication_ports;
pub use replication_ports::*;
pub mod bucket_replication;
pub use bucket_replication::*;
pub mod bucket_replication_utils;
pub use bucket_replication_utils::*;
pub mod bucket_replication_utils_gen;
pub mod replication_trust;
pub use replication_trust::*;
