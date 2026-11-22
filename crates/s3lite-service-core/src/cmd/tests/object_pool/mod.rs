//! The erasure object engine under the pool layer, driven through a real object layer on temporary drives: objects,
//! sets, pools, healing, decommission and rebalance.
pub mod fixture;

pub mod smoke;

pub mod pool_meta;

pub(crate) mod rebalance_meta;

pub mod http_stats;

pub mod objects;

pub mod pool_space;

pub mod event_notification;

pub(crate) mod handler_api;

pub mod pools;

pub mod decommission;

pub mod rebalance;

pub mod multipart;

pub mod heal;

pub(crate) mod set_hashing;

pub mod damaged;

pub mod put_object;

pub mod lock_state;

pub(crate) mod object_layer_api;

pub(crate) mod set_topology;

pub(crate) mod delete_flows;

pub(crate) mod ilm_pools;

pub mod tiering;

pub(crate) mod locks_and_heal_status;

pub(crate) mod restore_pools;

pub(crate) mod shared_lock;

pub(crate) mod repl_bed;

pub(crate) mod repl_deletes;

pub(crate) mod repl_multipart;

pub(crate) mod user_providers;

pub(crate) mod tier_ownership;

pub(crate) mod repl_destinations;

pub(crate) mod repl_mrf_resync;

pub(crate) mod data_usage_load;

pub(crate) mod site_sys;

pub(crate) mod iam_revision_replay;

pub(crate) mod iam_revision_save;

pub(crate) mod scanner_abandoned;

pub(crate) mod iam_sys_gaps;

pub(crate) mod heal_set_direct;
