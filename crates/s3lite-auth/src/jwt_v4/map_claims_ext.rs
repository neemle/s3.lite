use base64::Engine as _;
use crate::prelude::Result;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::any::Any;
use s3lite_time::Timestamp;
use anyhow::anyhow;
use serde_json::{Map, Value};

/// Helper methods of Go's MapClaims.
pub trait MapClaimsExt {
    fn verify_expires_at(&self, cmp: i64, request: bool) -> bool;
    fn verify_issued_at(&self, cmp: i64, request: bool) -> bool;
    fn verify_not_before(&self, cmp: i64, request: bool) -> bool;
}
