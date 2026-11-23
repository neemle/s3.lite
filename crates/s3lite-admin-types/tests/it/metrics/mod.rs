//! Realtime metrics: bit masks, merge rules of every metric family, ordered maps and Go time encodings.

mod metrics_merge;
mod metrics_realtime;

use metrics_merge::{disk_metric, rpc};
