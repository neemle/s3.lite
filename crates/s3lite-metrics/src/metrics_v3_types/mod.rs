//! PORT OF go-src/cmd/metrics-v3-types.go (515 lines)

#![warn(unused_must_use)]

#[cfg(test)]
mod collector_path_tests;
#[cfg(test)]
mod new_metrics_group_tests;

mod constants;
mod md_join;

pub use constants::RANGE_L;
pub use md_join::{
    join_bucket_loaders, join_loaders, metric_type_string, new_bucket_metrics_group,
    new_counter_md, new_gauge_md, new_metrics_group, set_histogram_values,
};
