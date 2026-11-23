use s3lite_api::cmd::*;
use s3lite_types::cmd::*;
use s3lite_erasure::cmd::*;
use s3lite_time::Timestamp;
use chrono::DateTime;
use serde_json::Value;
use std::path::PathBuf;

pub(super) const VECTORS: &str = include_str!("../fixtures/go_legacy/vectors.json");
