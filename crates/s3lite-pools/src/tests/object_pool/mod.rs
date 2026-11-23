//! The erasure object engine under the pool layer, driven through a real object layer on temporary drives: objects,
//! sets, pools, healing, decommission and rebalance.
pub(crate) mod fixture;

pub(crate) mod smoke;

pub(crate) mod pool_meta;

pub(crate) mod rebalance_meta;

pub(crate) mod http_stats;

pub mod objects;

pub(crate) mod pool_space;

pub(crate) mod event_notification;

pub(crate) mod handler_api;

pub(crate) mod pools;

pub mod decommission;

pub(crate) mod rebalance;

pub mod multipart;

pub mod heal;

pub(crate) mod set_hashing;

pub(crate) mod damaged;

pub mod put_object;

pub(crate) mod lock_state;

pub(crate) mod object_layer_api;

pub(crate) mod set_topology;

pub(crate) mod delete_flows;

pub(crate) mod ilm_pools;

pub(crate) mod tiering;

pub(crate) mod locks_and_heal_status;

pub(crate) mod restore_pools;

pub(crate) mod shared_lock;

pub(crate) mod tier_ownership;

pub(crate) mod scanner_abandoned;

pub(crate) mod heal_set_direct;
