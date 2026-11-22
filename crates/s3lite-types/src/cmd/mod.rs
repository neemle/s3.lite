//! Layered `cmd` namespace of this crate (technique E3 of the workspace split plan): the Go package `cmd` is one
//! namespace, so the moved stems keep their `use super::*;` and find the names of the lower crates and of the relocated
//! items here, exactly as they found them in the monolith.
#![warn(unused_must_use)]

// Names the stems of this crate used to get from sibling stems of `cmd` that live in lower crates or moved earlier
// (W3 phase 1 relocations). Private `use`: visible to the child modules through their `use super::*`, not re-exported.
use crate::reloc::{
    api_errors::*, erasure::*, hostnet::*, ilm::*, layout::*, readers::*, replication::*,
    reserved::*, usage_cache::*, xl_consts::*,
};
use s3lite_kernel::domain::kernel::hostaddr::*;
use s3lite_kernel::domain::kernel::miscutil::*;
use s3lite_kernel::domain::kernel::objnames::*;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_admin_types::ProxyMetric;
use crate::domain::types::*;
use crate::reloc::misc::*;
use subsys_log::*;
use s3lite_sio as sio;

mod subsys_log;
pub(crate) mod meta_decrypter;
pub mod byte_pool;
pub use meta_decrypter::*;
pub mod bucket_options;
pub use bucket_options::*;
pub(crate) mod bucket_stats;
pub use bucket_stats::*;
pub(crate) mod bucket_stats_gen;
pub use bucket_stats_gen::*;
pub mod endpoint;
pub use endpoint::*;
pub(crate) mod endpoint_ellipses;
pub use endpoint_ellipses::*;
pub(crate) mod httprange;
pub use httprange::*;
pub(crate) mod object_api_datatypes;
pub use object_api_datatypes::*;
pub(crate) mod object_api_datatypes_gen;
pub use object_api_datatypes_gen::*;
pub(crate) mod object_api_errors;
pub use object_api_errors::*;
pub mod setup_type;
pub use setup_type::*;
pub(crate) mod storage_datatypes;
pub use storage_datatypes::*;
pub(crate) mod storage_datatypes_gen;
pub use storage_datatypes_gen::*;
pub mod storage_errors;
pub use storage_errors::*;
pub(crate) mod xl_storage_delete_marker;
pub(crate) use xl_storage_delete_marker::*;
pub(crate) mod xl_storage_errors;
pub use xl_storage_errors::*;
pub(crate) mod xl_storage_format_utils;
pub use xl_storage_format_utils::*;
pub(crate) mod xl_storage_format_v1;
pub use xl_storage_format_v1::*;
pub(crate) mod xl_storage_format_v1_gen;
pub(crate) mod xl_storage_format_v2;
pub use xl_storage_format_v2::*;
pub(crate) mod xl_storage_format_v2_gen;
pub(crate) mod xl_storage_format_v2_legacy;
pub(crate) mod xl_storage_format_v2_string;
pub(crate) mod xl_storage_free_version;
pub(crate) mod xl_storage_meta_inline;
pub(crate) mod xl_storage_meta_prefix;
pub use xl_storage_meta_prefix::*;
pub use xl_storage_meta_inline::*;
pub mod erasure_metadata_impls;
pub use erasure_metadata_impls::*;
pub(crate) mod object_info_impls;
pub mod data_usage_utils;
pub use data_usage_utils::*;
pub mod restore_attempt;
pub use restore_attempt::*;
