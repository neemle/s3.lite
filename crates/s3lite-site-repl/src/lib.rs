//! s3lite-site-repl (rank R7): Site replication: the replicated site group, IAM and bucket metadata forwarding, resync and the heal loop
//!
//! Peeled off the core by the hub-ports work (DOS-101..106): the stems moved here keep their Go-port layout and find the
//! names of the core `cmd` namespace through the environment below; the core reaches this crate only through the traits of
//! `s3lite-ports::hubs` (installed in the process state by the composition root).
#![warn(unused_must_use)]
#![recursion_limit = "256"]

// Name environment of the core `cmd` namespace.
use s3lite_config::internal::config;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use std::collections::HashMap;
use base64::Engine as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xmlio as xml;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_service_core::cmd::{
    AppState, BucketMetadata, BucketVersioningQueries, buckets, cfg, document, done,
    new_bucket_metadata,
};
use s3lite_service_core::cmd::batch_types::BatchMetricsView;
use s3lite_service_core::cmd::hub_ports::{PoolDecommissionControl, TierConfigEditing, lock};
use s3lite_service_core::cmd::replication_types::{
    RESYNC_CANCELED, RESYNC_COMPLETED, RESYNC_FAILED, RESYNC_PENDING, RESYNC_STARTED, ResyncOpts,
    ResyncStatusType, TargetReplicationResyncStatus,
};
use s3lite_service_core::cmd::site_replication_types::{
    SiteResyncMetrics, SiteResyncMetricsState, SiteResyncStatus, enable_peer_bucket_versioning,
    site_resync_status,
};
use s3lite_crypto::internal::crypto::sse::Type as _;
use s3lite_hash::internal::hash::reader::part_02_impl_reader::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_iam::DataUsageCacheIO;
use s3lite_iam::ReaderPtr as _;
use s3lite_iam::ReqInfoPtr as _;
use s3lite_iam::Store as _;
use s3lite_iam::Type as _;
use s3lite_service_core::{admin_types, internal, pkg, s3_client};
pub use s3lite_site_repl_metrics::*;
mod prelude {
    pub use s3lite_service_core::prelude::*;
}
pub mod site_replication;
pub use site_replication::*;

pub mod sr_deps_ports;
pub use sr_deps_ports::*;
pub mod site_replication_metadata;
pub use site_replication_metadata::*;

#[cfg(test)]
mod site_resync_metrics_tests;
