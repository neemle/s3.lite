//! Hand written logic of the contract that is not plain serde: kernel versions, config constants, trace and log masks,
//! tier configuration, bucket targets and quotas, batch job types, GoMap and the speedtest timings.

mod go_trace;
mod tier_config;

use go_trace::{json};
