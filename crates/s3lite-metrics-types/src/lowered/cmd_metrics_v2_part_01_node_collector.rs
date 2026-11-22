//! Items lowered out of `cmd/metrics_v2/part_01_node_collector` so that the crates form a DAG (services split, phase A).

use s3lite_service_core::cmd::MetricSubsystem;
use std::borrow::Cow;

pub const CPU_SUBSYSTEM: MetricSubsystem = Cow::Borrowed("cpu_avg");
