#![warn(unused_must_use)]

mod erasure_server_pools_pool_decommission1;
mod erasure_objects_erasure_server_pool_decom1;
mod erasure_server_pools_pool_decommission2;
mod constants;
mod pool_walk;
mod erasure_server_pools_pool_decommission3;
mod decommission_attempt;
mod decommission_entry_move;
mod decom_metrics;
mod decom_step;
mod decom_audit;
mod first_failure;
mod erasure_server_pools_pool_decommission4;
mod erasure_server_pools_pool_decommission4_erasure_server_pools_pool_decommission4;
mod erasure_server_pools_pool_decommission5;
mod movement_audit;

#[cfg(test)]
mod decommission_tests;
#[cfg(test)]
mod tier_cleanup_tests;

pub use erasure_server_pools_pool_decommission1::ErasureServerPoolsPoolDecommission1;
pub use erasure_objects_erasure_server_pool_decom1::ErasureObjectsErasureServerPoolDecom1;
pub use erasure_server_pools_pool_decommission2::ErasureServerPoolsPoolDecommission2;
pub use pool_walk::PoolWalk;
pub use erasure_server_pools_pool_decommission3::ErasureServerPoolsPoolDecommission3;
pub use decommission_attempt::DecommissionAttempt;
pub use decommission_entry_move::DecommissionEntryMove;
pub use decom_metrics::DecomMetrics;
pub use decom_step::DecomStep;
pub use decom_audit::{audit_log_decom, audit_log_movement};
pub use first_failure::FirstFailure;
pub use erasure_server_pools_pool_decommission4::ErasureServerPoolsPoolDecommission4;
pub use erasure_server_pools_pool_decommission5::ErasureServerPoolsPoolDecommission5;
pub use movement_audit::MovementAudit;

