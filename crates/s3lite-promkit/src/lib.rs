#![allow(unused_imports)] #![warn(unused_must_use)]
//! s3lite-promkit: the glue between the s3.lite metrics trees and the `prometheus` crate (tikv, plain model, no protobuf).
//!
//! The metrics v2 / v3 trees produce dynamic const samples (name, help, labels and value known only at scrape time).
//! [`Sample`] describes one, [`families`] groups samples into `MetricFamily` values and [`Unchecked`] turns a closure that
//! yields samples into a `prometheus::core::Collector` (one placeholder descriptor, like a Go "unchecked" collector).
//! [`Gather`] / [`gather_all`] merge registries, [`encode_text`] writes the Prometheus text format 0.0.4.
mod gather;
mod process;
mod sample;

pub use gather::{encode_text, gather_all, merge, Gather, TEXT_CONTENT_TYPE};
pub use process::process_collector;
pub use prometheus;
pub use prometheus::core::{Collector, Desc};
pub use prometheus::proto::{self, MetricFamily};
pub use prometheus::{GaugeVec, HistogramOpts, HistogramVec, Opts, Registry};
pub use sample::{families, fq_name, Kind, Sample, SampleSource, Shared, Unchecked};
