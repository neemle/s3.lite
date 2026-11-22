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

pub(crate) mod repl_bed;

pub(crate) mod repl_deletes;

pub(crate) mod repl_multipart;

// DEBT(DOS-101, stage 2): needs the IAM service (crate s3lite-iam) or site replication, which the core cannot build; port to the services test bed
#[cfg(any())]
pub(crate) mod user_providers;

pub(crate) mod tier_ownership;

pub(crate) mod repl_destinations;

pub(crate) mod repl_mrf_resync;

pub(crate) mod data_usage_load;

// DEBT(DOS-101, stage 2): needs the IAM service (crate s3lite-iam) or site replication, which the core cannot build; port to the services test bed
#[cfg(any())]
pub(crate) mod site_sys;

// DEBT(DOS-101, stage 2): needs the IAM service (crate s3lite-iam) or site replication, which the core cannot build; port to the services test bed
#[cfg(any())]
pub(crate) mod iam_revision_replay;

// DEBT(DOS-101, stage 2): needs the IAM service (crate s3lite-iam) or site replication, which the core cannot build; port to the services test bed
#[cfg(any())]
pub(crate) mod iam_revision_save;

pub(crate) mod scanner_abandoned;

// DEBT(DOS-101, stage 2): needs the IAM service (crate s3lite-iam) or site replication, which the core cannot build; port to the services test bed
#[cfg(any())]
pub(crate) mod iam_sys_gaps;

pub(crate) mod heal_set_direct;
