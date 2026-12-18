
#![warn(unused_must_use)]

// The reference method values (e.g. `opts.replicaObjectInfo = z.replicaObjectInfo`) are bound
// through this macro: it closes over an Arc<erasureServerPools> and forwards.
macro_rules! method_value {
    ($z:expr_2021, $m:ident, ($($p:ident),*), ($($arg:expr_2021),*)) => {{
        let zc = $z;
        Arc::new(move |$($p),*| {
            let z = zc.clone();
            Box::pin(async move { z.$m($($arg),*).await })
        })
    }};
}

#[cfg(test)]
mod small_pure_tests;
#[cfg(test)] pub(crate) mod pool_fixture_tests;
#[cfg(test)] pub(crate) mod tier_fixture_tests;
#[cfg(test)]
pub(crate) mod pool_drive_tests;
#[cfg(test)]
mod pools_builder_tests;
#[cfg(test)]
mod object_listing_tests;
#[cfg(test)]
mod object_paths_tests;
#[cfg(test)]
mod versioned_paths_tests;
#[cfg(test)]
mod pool_rules_tests;
#[cfg(test)]
mod walk_rules_tests;
#[cfg(test)]
mod health_report_tests;
#[cfg(test)]
mod multipart_paths_tests;
#[cfg(test)]
mod multipart_refusals_tests;
#[cfg(test)]
mod multipart_replica_tests;
#[cfg(test)]
mod get_put_refusals_tests;
#[cfg(test)]
mod listing_paths_tests;
#[cfg(test)]
mod walk_listing_tests;
#[cfg(test)]
pub(crate) mod pool_engine_tests;
#[cfg(test)]
mod bulk_delete_tests;
#[cfg(test)]
mod reconciled_bulk_tests;
#[cfg(test)]
mod multipart_new_tests;
#[cfg(test)]
mod multipart_pools_tests;
#[cfg(test)]
mod bucket_delete_tests;
#[cfg(test)]
mod bucket_site_delete_tests;
#[cfg(test)]
mod bucket_delete_walk_tests;
#[cfg(test)]
mod walk_verdict_tests;
#[cfg(test)]
mod get_put_paths_tests;
#[cfg(test)]
mod list_buckets_tests;
#[cfg(test)]
mod pool_info_tests;
#[cfg(test)]
mod object_read_tests;
#[cfg(test)]
mod reconciled_delete_tests;
#[cfg(test)]
mod make_ns_tests;
#[cfg(test)]
mod copy_list_tests;
#[cfg(test)]
mod pools_delete_tests;
#[cfg(test)]
mod delete_paths_tests;
#[cfg(test)]
mod replica_guard_tests;
#[cfg(test)]
mod heal_listing_tests;
#[cfg(test)]
mod object_layer_surface_tests;
mod erasure_server_pools;
mod erasure_server_pools_get_pool;
mod erasure_server_pools_pool_info;
mod erasure_server_pools_make_ns;
mod erasure_server_pools_get_put;
mod erasure_server_pools_delete;
mod erasure_server_pools_copy_list;
mod erasure_server_pools_new;
mod erasure_server_pools_abort_complete;
mod erasure_server_pools_delete_complete;
mod erasure_server_pools_site_delete;
mod erasure_server_pools_heal_list;
mod erasure_server_pools_put_transition;
mod erasure_server_pools_decom;
mod pools_builder;
mod delete_marker;
mod pool_available_space;
mod server_pools_available_space;
mod pool_errs;
mod scan_shared;
#[cfg(test)]
mod scan_shared_tests;
#[cfg(test)]
mod get_pool_tests;
mod pool_read;
mod pools_delete;
mod data_deletes;
mod pool_batch;
mod bulk_delete;
mod object_listing;
mod constants;
mod walk_cancel;
mod set_listing;
mod walk_results;
mod entry_converter;
mod listing_merge;
mod entry_healer;
mod heal_run;
mod set_health;
mod health_report;

pub use erasure_server_pools::ErasureServerPools;
pub use delete_marker::{
    assemble_server_pools, delete_quorum_missing, deletes_data, max_keys_plus_one, pool_readable,
    split_listing, truncate_to,
};
pub use pool_available_space::PoolAvailableSpace;
pub use server_pools_available_space::ServerPoolsAvailableSpace;
pub use pool_errs::PoolErrs;
pub use constants::{LIST_BUCKETS_CACHE, VMWARE};
pub use s3lite_types::reloc::erasure::CopyObjectPlan;
pub use s3lite_types::reloc::erasure::HealObjectFn;
pub use s3lite_types::reloc::erasure::HealthOptions;
pub use s3lite_types::reloc::erasure::HealthResult;
pub use s3lite_types::reloc::erasure::HealthResultESHealth;

#[cfg(test)]
mod put_transition_tests;
