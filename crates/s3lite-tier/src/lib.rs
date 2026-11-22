//! s3lite-tier: part of the services split (see spec "Services split map").
#![warn(unused_must_use)]
#![recursion_limit = "256"]

// Name environment of the core `cmd` namespace (services split).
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
    api_errors::*, api_shapes::*, erasure::*, hostnet::*, iam::*, ilm::*, layout::*, locking::*, misc::*, readers::*,
    replication::*, reserved::*, usage::*, usage_cache::*,
};
use s3lite_kernel::domain::kernel::hostaddr::*;
use s3lite_kernel::domain::kernel::miscutil::*;
use s3lite_kernel::domain::kernel::objnames::*;
use s3lite_service_core::cmd::*;

pub mod tier;
pub use tier::*;
pub mod tier_gen;
pub use tier_gen::*;
pub mod tier_last_day_stats;
pub use tier_last_day_stats::*;
pub mod tier_last_day_stats_gen;
pub use tier_last_day_stats_gen::*;
pub mod tier_sweeper;
pub use tier_sweeper::*;
pub mod warm_backend;
pub use warm_backend::*;
pub mod warm_backend_objstore;
pub use warm_backend_objstore::*;
