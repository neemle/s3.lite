//! PORT OF go-src/cmd/metrics-batch.go (the types moved to the core vocabulary `batch_types`; the tests stay here)
#![warn(unused_must_use)]
#[cfg(test)]
use super::*;
#[cfg(test)]
use s3lite_time::Timestamp;
#[cfg(test)]
use crate::admin_types;

#[cfg(test)]
mod tests;
