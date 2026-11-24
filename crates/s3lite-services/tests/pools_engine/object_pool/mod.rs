//! The erasure object engine under the pool layer, driven through a real object layer on temporary drives: objects,
//! sets, pools, healing, decommission and rebalance.
pub mod fixture;

pub mod smoke;

pub mod pool_meta;

pub mod rebalance_meta;

pub mod http_stats;

pub mod objects;

pub mod pool_space;

pub mod event_notification;

pub mod handler_api;

pub mod pools;

pub mod decommission;

pub mod rebalance;

pub mod multipart;

pub mod heal;

pub mod set_hashing;

pub mod damaged;

pub mod put_object;

pub mod lock_state;

pub mod object_layer_api;

pub mod set_topology;

pub mod delete_flows;

pub mod ilm_pools;

pub mod tiering;

pub mod locks_and_heal_status;

pub mod restore_pools;

pub mod shared_lock;

pub mod tier_ownership;

pub mod scanner_abandoned;

pub mod heal_set_direct;

mod sets_tests;

mod locks_tests;

mod purge_records_tests;
mod small_gaps;
