//! PORT OF go-src/cmd/globals.go (491 lines)

#![warn(unused_must_use)]

mod constants;
mod iam_state_impls;

pub use constants::{
    DISK_ASSUME_UNKNOWN_SIZE, DISK_FILL_FRACTION, DISK_MIN_INODES, DISK_RESERVE_FRACTION,
    GLOBAL_DIR_SUFFIX_WITH_SLASH, GLOBAL_MAX_SKEW_TIME, GLOBAL_NET_PERF_MIN_DURATION,
    GLOBAL_OBJECT_PERF_BUCKET, GLOBAL_OBJECT_PERF_USER_METADATA, GLOBAL_REFRESH_IAM_INTERVAL,
    GLOBAL_SRV_DEFAULT_OWNER_ID, GLOBAL_SRV_DEFAULT_PORT, GLOBAL_SRV_DEFAULT_REGION,
    MAX_BUCKET_SSE_CONFIG_SIZE, STANDARD_EXCLUDE_COMPRESS_CONTENT_TYPES,
    STANDARD_EXCLUDE_COMPRESS_EXTENSIONS,
};
pub use s3lite_state::AtomicPointer;
pub use s3lite_state::NotInitialized;
pub use s3lite_state::Svc;
pub use crate::domain::kernel::objnames::GLOBAL_DIR_SUFFIX;
pub use s3lite_types::cmd::setup_type::GLOBAL_SRV_MODE_DIST_ERASURE;
pub use s3lite_types::cmd::setup_type::GLOBAL_SRV_MODE_ERASURE;
pub use s3lite_types::cmd::setup_type::GLOBAL_SRV_MODE_ERASURE_SD;
pub use s3lite_types::cmd::setup_type::GLOBAL_SRV_MODE_FS;
pub use s3lite_types::reloc::layout::DisksLayout;
pub use s3lite_types::reloc::layout::PoolDisksLayout;
pub use s3lite_types::reloc::layout::ServerCtxt;
pub use s3lite_types::reloc::misc::GLOBAL_SRV_DEFAULT_STORAGE_CLASS;
pub use crate::domain::kernel::hostaddr::GLOBAL_DNS_CACHE;
