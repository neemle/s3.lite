//! s3lite-multipart (rank R7): Multipart uploads of one erasure set: new, put part, list, complete and abort on the drives of a set, and the scan of stale uploads
//!
//! Peeled off the core by the hub-ports work (DOS-101..106): the stems moved here keep their Go-port layout and find the
//! names of the core `cmd` namespace through the environment below; the core reaches this crate only through the traits of
//! `s3lite-ports::hubs` (installed in the process state by the composition root).
#![warn(unused_must_use)]
#![recursion_limit = "256"]

// Name environment of the core `cmd` namespace.
use anyhow::Result;
use std::sync::Arc;
use s3lite_s3client::pkg::set;
use s3lite_types::cmd::{FileInfo, MultipartInfo, SlowDown};
use s3lite_types::reloc::usage_cache::LegacyUsageCache;
use base64::Engine as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::storage::{StorageAPI, StoragePath, VersionLoc};
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_xl_storage::cmd::{disk, open};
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
use s3lite_config::internal::config::drive;
use s3lite_erasure::cmd::ReadAt;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
pub use s3lite_service_core::cmd::*;
#[cfg(test)]
use s3lite_service_core::cmd::{BucketMetadataStore, buckets, cfg, host, new_ns_lock};
#[cfg(test)]
use s3lite_service_core::cmd::hub_ports::{LifecycleSysHandle, NotificationRules, RemoteTargetAdministration};
#[cfg(test)]
use s3lite_service_core::cmd::pools_types::MultipartListingError;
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
    
}

pub use s3lite_objects::*;
pub mod erasure_multipart;
pub use erasure_multipart::*;
pub mod erasure_multipart_listing;
pub use erasure_multipart_listing::*;

