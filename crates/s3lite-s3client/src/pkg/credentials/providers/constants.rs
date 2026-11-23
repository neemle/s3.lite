use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::base::Result;
use std::time::Duration;
use chrono::{DateTime, Utc};
use parking_lot::Mutex;
use crate::pkg::credentials::credentials::{Provider, Value};
use crate::types::ErrorResponse;
use crate::xml;

/// Fraction of the credential lifetime after which they are considered expired (Go: defaultExpiryWindow).
pub(super) const DEFAULT_EXPIRY_WINDOW: f64 = 0.8;

pub(super) const STS_VERSION: &str = "2011-06-15";
