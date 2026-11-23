//! A rebalance of the first pool of a node moves the versions, the markers and the multipart objects of the pool into the
//! other pool, leaves what ILM expires or what lives in a warm tier, and ends in the status that an admin reads.

mod constants;
mod rebalance_object;
mod it_that;
mod trace;

pub use rebalance_object::{arm_pool, drain};

use constants::{COMPLETED, DAY, STARTED, STOPPED};
use rebalance_object::{arm, rebalance, stats_of, status_of, trace_of, wait_for_end};
use it_that::{stop};
use trace::{Trace};
