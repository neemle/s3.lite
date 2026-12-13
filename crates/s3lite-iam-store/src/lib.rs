//! s3lite-iam-store (rank R7): IAM store: the cached identities, policies and groups of a node (IAMStoreSys), their persistence in the object layer or etcd, and the revision protocol that orders the changes
//!
//! Peeled off the core by the hub-ports work (DOS-101..106): the stems moved here keep their port layout and find the names of the
//! core `cmd` namespace through the environment below; the core reaches this crate only through the traits of `s3lite-ports::hubs`
//! (installed in the process state by the composition root).
#![warn(unused_must_use)]
#![recursion_limit = "256"]

// Name environment of the core `cmd` namespace.
use s3lite_ports::hubs::iam::*;
use s3lite_types::cmd::*;
use s3lite_types::domain::types::*;
use s3lite_ports::cmd::*;
use s3lite_xl_storage::cmd::*;
use s3lite_rpc_client::cmd::*;
use s3lite_erasure::cmd::*;
use s3lite_etcd::cmd::*;
use s3lite_types::reloc::{
    api_errors::*, hostnet::*, iam::*, ilm::*, layout::*, locking::*, misc::*, reserved::*, usage::*, usage_cache::*,
};
use s3lite_kernel::domain::kernel::hostaddr::*;
use s3lite_kernel::domain::kernel::miscutil::*;
use s3lite_kernel::domain::kernel::objnames::*;
use s3lite_service_core::domain::kernel::dynamic_timeouts::*;
pub use s3lite_service_core::cmd::*;
pub use s3lite_batch::*;
pub use s3lite_service_core::{admin_types, domain, envs, internal, pkg, ports, s3_client, sio, kes_client};
pub use s3lite_grid::{impl_round_tripper_inherent, impl_round_tripper_msgp, impl_round_tripper_serde};
pub(crate) mod prelude {
    pub use s3lite_service_core::prelude::*;
}
/// The old `crate::cmd::...` paths of the moved stems.
pub(crate) mod cmd {
    
}

pub mod iam_store;
pub use iam_store::*;
pub mod iam_object_store;
pub use iam_object_store::*;
pub mod iam_etcd_store;
pub use iam_etcd_store::*;
pub mod iam_revision;
pub use iam_revision::*;
pub mod iam_revision_index;
pub use iam_revision_index::*;
pub mod iam_group_revision;
pub use iam_group_revision::*;
pub mod batch_policy_snapshot;
pub use batch_policy_snapshot::*;
pub mod auth_ports;
pub use auth_ports::*;
#[cfg(test)]
mod auth_ports_tests;
pub mod iam_replication_types;
pub use iam_replication_types::*;
mod removed_records;
pub mod batch_policy_reads;
pub use batch_policy_reads::*;
#[cfg(test)]
mod batch_policy_reads_tests;
