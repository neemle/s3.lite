//! Items lowered out of `cmd/object_api_common` so that the crates form a DAG (services split, phase A).

use s3lite_kernel::domain::kernel::units;
// Buckets meta prefix (defined in s3lite-types, next to the other storage layout constants).
pub use s3lite_types::reloc::misc::BUCKET_META_PREFIX;
// storageOpts lives in s3lite-erasure (the engine opens its drives through the environment hook).
pub use s3lite_erasure::env::StorageOpts;

// TLDR..
// Not used anymore xl.meta captures the right blockSize
// so blockSizeV2 should be used for all future purposes.
// this value is kept here to calculate the max API
// requests based on RAM size for existing content.
pub const BLOCK_SIZE_V1: i64 = 10 * units::MIB;
