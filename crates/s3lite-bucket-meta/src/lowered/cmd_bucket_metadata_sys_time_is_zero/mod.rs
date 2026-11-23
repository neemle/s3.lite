//! Items lowered out of `cmd/bucket_metadata_sys/part_01_time_is_zero` so that the crates form a DAG (services split, phase A).

mod bucket_metadata_sys_data;
mod bucket_loads;
mod bucket_metadata_sys;
mod lifecycle_delete;

pub use bucket_metadata_sys_data::BucketMetadataSysData;
pub use bucket_loads::BucketLoads;
pub use bucket_metadata_sys::BucketMetadataSys;
pub use lifecycle_delete::lifecycle_delete_config;
