//! s3lite-pool-listing (rank R7): Listing over the server pools: the merged listing cache walk of the pools, the resolution of listing groups and the listing cache maintenance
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
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_metacache::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
pub use s3lite_service_core::cmd::*;
pub use s3lite_request_auth::{authorize_request_with, signed_header_names, validate_admin_signature_with};
#[cfg(test)]
use s3lite_service_core::cmd::cfg;
#[cfg(test)]
use s3lite_batch::ReaderPtr as _;
#[cfg(test)]
use s3lite_batch::ReqInfoPtr as _;
#[cfg(test)]
use s3lite_batch::Store as _;
#[cfg(test)]
use s3lite_batch::Type as _;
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
pub use s3lite_objects::*;
pub use s3lite_multipart::*;
pub use s3lite_sets::*;
pub use s3lite_restore::*;
pub(crate) mod prelude {
    pub use s3lite_service_core::prelude::*;
}
/// The old `crate::cmd::...` paths of the moved stems.
pub(crate) mod cmd {
    
}

pub use s3lite_pools::*;
pub mod metacache_server_pool;
pub use metacache_server_pool::*;

