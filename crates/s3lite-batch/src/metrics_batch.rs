//! PORT OF go-src/cmd/metrics-batch.go (78 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;
use crate::admin_types;

#[cfg(test)]
mod tests;
