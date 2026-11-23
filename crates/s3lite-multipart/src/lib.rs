//! s3lite-multipart (rank R7): Multipart uploads of one erasure set: new, put part, list, complete and abort on the drives of a set, and the scan of stale uploads
//!
//! Peeled off the core by the hub-ports work (DOS-101..106): the stems moved here keep their Go-port layout and find the
//! names of the core `cmd` namespace through the environment below; the core reaches this crate only through the traits of
//! `s3lite-ports::hubs` (installed in the process state by the composition root).
#![warn(unused_must_use)]
#![recursion_limit = "256"]

// Name environment of the core `cmd` namespace.
use s3lite_types::cmd::{FileInfo, MultipartInfo, SlowDown};
use base64::Engine as _;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::storage::{StorageAPI, StoragePath, VersionLoc};
use s3lite_xl_storage::cmd::open;
use s3lite_xl_storage::host::XlStorageHost;
use s3lite_erasure::cmd::ReadAt;
pub use s3lite_service_core::cmd::*;
#[cfg(test)]
use s3lite_service_core::cmd::{BucketMetadataStore, buckets, cfg, new_ns_lock};
#[cfg(test)]
use s3lite_service_core::cmd::hub_ports::{LifecycleSysHandle, NotificationRules, RemoteTargetAdministration};
#[cfg(test)]
use s3lite_service_core::cmd::pools_types::MultipartListingError;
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
    
}

pub use s3lite_objects::*;
pub mod erasure_multipart;
pub use erasure_multipart::*;
pub mod erasure_multipart_listing;
pub use erasure_multipart_listing::*;

