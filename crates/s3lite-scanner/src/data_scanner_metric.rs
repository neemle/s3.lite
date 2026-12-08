#![warn(unused_must_use)]

// go:generate stringer -type=scannerMetric -trimprefix=scannerMetric $GOFILE

pub use crate::cmd::ScannerMetric::*;







#[cfg(test)]
mod tests;
