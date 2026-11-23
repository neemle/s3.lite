#![warn(unused_must_use)]
mod part_03_impl_erasure_server_pools;
mod part_04_impl_erasure_server_pools;
mod part_05_decom_metrics;
mod part_06_impl_erasure_server_pools;
pub use part_03_impl_erasure_server_pools::*;
pub use part_05_decom_metrics::*;
pub use part_06_impl_erasure_server_pools::*;
pub use part_03_impl_erasure_server_pools::{ErasureObjectsErasureServerPoolDecom1};
pub use part_03_impl_erasure_server_pools::{ErasureServerPoolsPoolDecommission1, ErasureServerPoolsPoolDecommission2};
pub use part_04_impl_erasure_server_pools::{ErasureServerPoolsPoolDecommission3};
pub use part_05_decom_metrics::{ErasureServerPoolsPoolDecommission4};
pub use part_06_impl_erasure_server_pools::{ErasureServerPoolsPoolDecommission5};
