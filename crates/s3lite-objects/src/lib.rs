//! s3lite-objects (rank R7): Object engine of one erasure set: ErasureObjects (get/put/delete/copy, multipart, healing of objects, metacache blocks) over the drives of a set
//!
//! Peeled off the core by the hub-ports work (DOS-101..106): the stems moved here keep their Go-port layout and find the
//! names of the core `cmd` namespace through the environment below; the core reaches this crate only through the traits of
//! `s3lite-ports::hubs` (installed in the process state by the composition root).
#![warn(unused_must_use)]
#![recursion_limit = "256"]

// Name environment of the core `cmd` namespace.
use base64::Engine as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use s3lite_xl_storage::host::XlStorageHost;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_metacache::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
pub use s3lite_service_core::cmd::*;
#[cfg(test)]
use s3lite_service_core::cmd::cfg;
#[cfg(test)]
use s3lite_service_core::cmd::Type as _;
#[cfg(test)]
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
#[cfg(test)]
use s3lite_service_core::prelude::ReaderPtr as _;
#[cfg(test)]
use s3lite_service_core::prelude::Store as _;
#[cfg(test)]
use s3lite_service_core::prelude::Type as _;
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

pub mod erasure;
pub use erasure::*;
pub mod erasure_common;
pub mod erasure_object;
pub use erasure_object::*;
pub mod erasure_healing;
pub use erasure_healing::*;
pub mod metacache_set;
pub use metacache_set::*;
pub mod metacache_walk;
pub use metacache_walk::*;
pub mod replica_content;
pub use replica_content::*;
pub mod erasure_version_purge;
pub mod object_layer_deps;
pub use object_layer_deps::*;
pub mod erasure_audit;
pub use erasure_audit::*;
pub mod object_tag_revision;
pub use object_tag_revision::*;
pub mod delete_all_errors;
pub use delete_all_errors::*;
pub mod expiry_lock_check;
pub use expiry_lock_check::*;
pub mod restore_generation;
pub use restore_generation::*;
pub mod restore_generation_key;
pub use restore_generation_key::*;
pub mod object_version_revision;
pub use object_version_revision::*;
pub mod erasure_delete_all;
