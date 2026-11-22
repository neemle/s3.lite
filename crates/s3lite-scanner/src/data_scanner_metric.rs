//! PORT OF go-src/cmd/data-scanner-metric.go (344 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use std::sync::atomic::{AtomicU64, Ordering};
use s3lite_admin_types as admin_types;
use s3lite_bucket_rules::internal::bucket::lifecycle;

// go:generate stringer -type=scannerMetric -trimprefix=scannerMetric $GOFILE

pub use crate::ScannerMetric::*;







#[cfg(test)]
pub mod tests;
