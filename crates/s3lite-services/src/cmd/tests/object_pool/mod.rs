//! The erasure object engine under the pool layer, driven through a real object layer on temporary drives: objects,
//! sets, pools, healing, decommission and rebalance.
mod fixture;

mod smoke;

mod pool_meta;

mod rebalance_meta;

mod http_stats;

mod objects;

mod pool_space;

mod event_notification;

mod handler_api;

mod pools;

mod decommission;

mod rebalance;

mod multipart;

mod heal;

mod set_hashing;

mod damaged;

mod put_object;

mod lock_state;

mod object_layer_api;

mod set_topology;

mod delete_flows;

mod ilm_pools;

mod tiering;

mod locks_and_heal_status;

mod restore_pools;

mod shared_lock;

mod repl_bed;

mod repl_deletes;

mod repl_multipart;

mod user_providers;

mod tier_ownership;

mod repl_destinations;

mod repl_mrf_resync;

mod data_usage_load;

mod site_sys;

mod iam_revision_replay;

mod iam_revision_save;

mod scanner_abandoned;

mod iam_sys_gaps;

mod heal_set_direct;
