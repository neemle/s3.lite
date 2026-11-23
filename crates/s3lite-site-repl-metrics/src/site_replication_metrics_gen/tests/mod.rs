//! The wire form of the metrics a site hands to the other nodes (the grid call that gathers them).

mod summary_metric;
mod that_statistics;

use summary_metric::{busy_stats, field_names, new_stats, one_field};
