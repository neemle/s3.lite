//! Items lowered out of `cmd/metrics_v2/part_01_node_collector` so that the crates form a DAG (services split, phase A).

use std::borrow::Cow;

// MetricSubsystem is the sub grouping for metrics within a namespace.
pub type MetricSubsystem = Cow<'static, str>;

pub const REPLICATION_SUBSYSTEM: MetricSubsystem = Cow::Borrowed("replication");

// MetricName are the individual names for the metric.
pub type MetricName = Cow<'static, str>;
