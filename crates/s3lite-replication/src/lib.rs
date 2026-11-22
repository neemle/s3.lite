//! s3lite-replication (rank R7): Bucket replication: the replication pool and workers, targets, resync, MRF, replication statistics
//!
//! Peeled off the core by the hub-ports work (DOS-101..106): the stems moved here keep their Go-port layout and find the
//! names of the core `cmd` namespace through the environment below; the core reaches this crate only through the traits of
//! `s3lite-ports::hubs` (installed in the process state by the composition root).
#![warn(unused_must_use)]
#![recursion_limit = "256"]

// Name environment of the core `cmd` namespace.
use s3lite_ports::hubs::iam::*;
use s3lite_sysio::fsmode::FileMode;
use s3lite_types::cmd::*;
use s3lite_types::domain::types::*;
use s3lite_ports::cmd::*;
use s3lite_xl_storage::cmd::*;
use s3lite_xl_storage::host::XlStorageHost;
use s3lite_metacache::cmd::*;
use s3lite_rpc_client::cmd::*;
use s3lite_rpc_proto::cmd::*;
use s3lite_erasure::cmd::*;
use s3lite_etcd::cmd::*;
use s3lite_types::reloc::{
    api_errors::*, api_shapes::*, erasure::*, hostnet::*, iam::*, ilm::*, layout::*, locking::*, misc::*,
    replication::*, reserved::*, usage::*, usage_cache::*,
};
use s3lite_kernel::domain::kernel::hostaddr::*;
use s3lite_kernel::domain::kernel::miscutil::*;
use s3lite_kernel::domain::kernel::objnames::*;
use s3lite_service_core::domain::kernel::dynamic_timeouts::*;
use s3lite_service_core::domain::types::erasure_errors::*;
use s3lite_service_core::domain::types::format_meta::*;
use s3lite_service_core::domain::types::hasher::*;
use s3lite_service_core::domain::types::last_minute::*;
use s3lite_service_core::domain::types::typed_errors::*;
use s3lite_service_core::domain::types::batch_job_common_types::*;
pub use s3lite_service_core::cmd::*;
use s3lite_iam::*;
pub use s3lite_service_core::{admin_types, domain, envs, internal, pkg, ports, s3_client, sio, kms_go};
pub use s3lite_grid::{impl_round_tripper_inherent, impl_round_tripper_msgp, impl_round_tripper_serde};
pub mod prelude {
    pub use s3lite_service_core::prelude::*;
}
/// The old `crate::cmd::...` paths of the moved stems.
pub mod cmd {
    pub use super::*;
}

pub mod hub_ports;
pub use hub_ports::*;
pub mod bucket_replication;
pub use bucket_replication::*;
pub mod bucket_replication_utils;
pub use bucket_replication_utils::*;
pub mod bucket_replication_utils_gen;
pub use bucket_replication_utils_gen::*;
pub mod bucket_replication_stats;
pub use bucket_replication_stats::*;
pub mod bucket_replication_metrics;
pub use bucket_replication_metrics::*;
pub mod bucket_targets;
pub use bucket_targets::*;
