//! PORT OF go-src/cmd/metrics-v2_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
use super::*;
use crate::prelude::*;

// MANUAL(msgp_gen): MetricDescription: Prometheus metric descriptor (-io=false)
// MANUAL(msgp_gen): MetricName: Prometheus metric label type (-io=false), alias of Cow
// MANUAL(msgp_gen): MetricNamespace: Prometheus metric label type (-io=false), alias of Cow
// MANUAL(msgp_gen): MetricSubsystem: Prometheus metric label type (-io=false), alias of Cow
// MANUAL(msgp_gen): MetricTypeV2: Prometheus metric label type (-io=false), alias of Cow
// MANUAL(msgp_gen): MetricV2: Prometheus metric (-io=false)
// MANUAL(msgp_gen): MetricsGroupOpts: not persisted or sent (metrics collector options, -io=false)
// MANUAL(msgp_gen): MetricsGroupV2: not persisted or sent (metrics collector, -io=false)
