//! s3lite-iam (rank R7): IAM service: IAMSys with its user, group, policy and service-account operations
//!
//! Peeled off the core by the hub-ports work (DOS-101..106): the stems moved here keep their Go-port layout and find the
//! names of the core `cmd` namespace through the environment below; the core reaches this crate only through the traits of
//! `s3lite-ports::hubs` (installed in the process state by the composition root).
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
pub use s3lite_heal::*;
pub use s3lite_ilm::*;
pub use s3lite_scanner::*;
pub use s3lite_service_core::{admin_types, domain, envs, internal, pkg, ports, s3_client, sio, kms_go};
pub use s3lite_grid::{impl_round_tripper_inherent, impl_round_tripper_msgp, impl_round_tripper_serde};
pub(crate) mod prelude {
    pub use s3lite_service_core::prelude::*;
}
/// The old `crate::cmd::...` paths of the moved stems.
pub(crate) mod cmd {
    pub use super::*;
}

mod iam_sys;
pub use iam_sys::*;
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
pub mod iam_replication_protocol;
pub use iam_replication_protocol::*;
pub mod batch_policy_snapshot;
pub use batch_policy_snapshot::*;
pub mod batch_policy_reads;
pub use batch_policy_reads::*;
pub mod iam_revision_peer;
pub use iam_revision_peer::*;

pub(crate) mod lowered;
pub use lowered::*;
pub mod auth_handler_unread_tags;
pub use auth_handler_unread_tags::*;

pub mod auth_ports;
pub use auth_ports::*;
