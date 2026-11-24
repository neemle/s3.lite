//! Gaps of the pool layer: rebalance, decommission, migration, listing and the operations that span several pools.
mod admin;
mod decom;
mod fixture;
mod ilm_moves;
mod listing;
mod more;
mod pool_ops;
mod rebalance;
mod sweep;
mod sweep_more;
mod warm;
mod gap_batch;
mod refused;
mod ruined;
mod mp_cache;
mod scanning;
mod sweeping;
