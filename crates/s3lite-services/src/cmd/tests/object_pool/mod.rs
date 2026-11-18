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
