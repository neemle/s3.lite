//! PORT OF go-src/cmd/metrics-batch.go (the types moved to the core vocabulary `batch_types`; the tests stay here)
#![warn(unused_must_use)]
#[cfg(test)]
use base64::Engine as _;
#[cfg(test)]
use s3lite_crypto::internal::crypto::Type as _;
#[cfg(test)]
use s3lite_hash::internal::hash::ReaderPtr as _;
#[cfg(test)]
use s3lite_logger::internal::logger::ReqInfoPtr as _;
#[cfg(test)]
use s3lite_logger::internal::store::Store as _;
#[cfg(test)]
use s3lite_time::Timestamp;
#[cfg(test)]
use crate::admin_types;

#[cfg(test)]
mod tests;
