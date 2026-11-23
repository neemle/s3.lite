//! A rebalance of the first pool of a node moves the versions, the markers and the multipart objects of the pool into the
//! other pool, leaves what ILM expires or what lives in a warm tier, and ends in the status that an admin reads.

mod constants;
mod rebalance_object;
mod it_that;
mod trace;

pub use rebalance_object::{arm_pool, drain};

