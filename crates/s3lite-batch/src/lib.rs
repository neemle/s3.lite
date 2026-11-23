//! s3lite-batch (rank R7): Batch jobs: replicate, expire, key rotate, their persistence, authorization, progress and metrics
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
    api_errors::*, hostnet::*, iam::*, ilm::*, layout::*, locking::*, misc::*,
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
pub use s3lite_heal::*;
pub use s3lite_ilm::*;
pub use s3lite_scanner::*;
pub use s3lite_service_core::{admin_types, domain, envs, internal, pkg, ports, s3_client, sio, kms_go};
pub use s3lite_grid::{impl_round_tripper_inherent, impl_round_tripper_msgp, impl_round_tripper_serde};
pub mod batch_ports;
pub use batch_ports::*;
pub mod prelude {
    pub use s3lite_service_core::prelude::*;
}
/// The old `crate::cmd::...` paths of the moved stems.
pub mod cmd {
    pub use super::*;
}

pub mod batch_authz;
pub use batch_authz::*;
pub mod batch_authz_gen;
pub use batch_authz_gen::*;
pub mod batch_expire;
pub use batch_expire::*;
pub mod batch_expire_gen;
pub use batch_expire_gen::*;
pub mod batch_handlers;
pub use batch_handlers::*;
pub mod batch_handlers_gen;
pub use batch_handlers_gen::*;
pub mod batch_progress;
pub use batch_progress::*;
pub mod batch_replicate;
pub use batch_replicate::*;
pub mod batch_replicate_gen;
pub use batch_replicate_gen::*;
pub mod batch_retry;
pub use batch_retry::*;
pub mod batch_rotate;
pub use batch_rotate::*;
pub mod batch_rotate_gen;
pub use batch_rotate_gen::*;
pub mod batchjobmetric_string;
pub use batchjobmetric_string::*;
pub mod metrics_batch;
pub use metrics_batch::*;

pub mod batch_job_info;
pub use batch_job_info::*;

pub mod batch_principal;
pub use batch_principal::*;

pub mod batch_policy_port;
pub use batch_policy_port::*;
