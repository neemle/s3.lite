//! s3lite-restore (rank R7): Restore of transitioned object versions: staging, publication and convergence of a restored copy on the drives of the sets
//!
//! Peeled off the core by the hub-ports work (DOS-101..106): the stems moved here keep their Go-port layout and find the
//! names of the core `cmd` namespace through the environment below; the core reaches this crate only through the traits of
//! `s3lite-ports::hubs` (installed in the process state by the composition root).
#![warn(unused_must_use)]
#![recursion_limit = "256"]

// Name environment of the core `cmd` namespace.
use s3lite_types::prelude::Engine as _;
use s3lite_ports::prelude::Engine as _;
use s3lite_xl_storage::prelude::Engine as _;
use s3lite_metacache::prelude::Engine as _;
use s3lite_erasure::prelude::Engine as _;
use s3lite_etcd::cmd::Engine as _;
pub use s3lite_service_core::cmd::*;
#[cfg(test)]
use s3lite_service_core::cmd::cfg;
#[cfg(test)]
use s3lite_service_core::prelude::Engine as _;
pub use s3lite_heal::*;
pub use s3lite_ilm::*;
pub use s3lite_scanner::*;
pub use s3lite_service_core::{admin_types, domain, envs, internal, pkg, ports, s3_client, sio, kms_go};
pub use s3lite_grid::{impl_round_tripper_inherent, impl_round_tripper_msgp, impl_round_tripper_serde};
pub use s3lite_objects::*;
pub use s3lite_multipart::*;
pub use s3lite_sets::*;
pub(crate) mod prelude {
    pub use s3lite_service_core::prelude::*;
}
/// The old `crate::cmd::...` paths of the moved stems.
pub(crate) mod cmd {
    pub use super::*;
}

pub mod restore_stage;
pub use restore_stage::*;

