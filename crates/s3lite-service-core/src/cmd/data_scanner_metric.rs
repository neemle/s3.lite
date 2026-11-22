//! PORT OF go-src/cmd/data-scanner-metric.go (344 lines)
#![warn(unused_must_use)]

use super::*;
use crate::prelude::*;
// go:generate stringer -type=scannerMetric -trimprefix=scannerMetric $GOFILE

pub use crate::cmd::ScannerMetric::*;







#[cfg(test)]
pub mod tests;
