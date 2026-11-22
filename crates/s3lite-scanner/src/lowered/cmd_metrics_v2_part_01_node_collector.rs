//! Items lowered out of `cmd/metrics_v2/part_01_node_collector` so that the crates form a DAG (services split, phase A).

use s3lite_service_core::cmd::MetricName;
use s3lite_service_core::cmd::MetricNamespace;
use s3lite_service_core::cmd::MetricSubsystem;
use std::borrow::Cow;
use s3lite_kernel::domain::kernel::cachevalue;

pub const CLUSTER_METRIC_NAMESPACE: MetricNamespace = Cow::Borrowed("minio_cluster");

pub const ILM_SUBSYSTEM: MetricSubsystem = Cow::Borrowed("ilm");

pub const TRANSITIONED_BYTES: MetricName = Cow::Borrowed("transitioned_bytes");

pub const TRANSITIONED_OBJECTS: MetricName = Cow::Borrowed("transitioned_objects");

pub const TRANSITIONED_VERSIONS: MetricName = Cow::Borrowed("transitioned_versions");
