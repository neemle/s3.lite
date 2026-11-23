use base64::Engine as _;
use crate::prelude::Result;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::any::Any;
use s3lite_time::Timestamp;
use anyhow::anyhow;
use serde_json::{Map, Value};

// ---------------------------------------------------------------------------------------------
// Claims

/// Claims must just have a Valid method that determines if the token is invalid for any supported reason.
pub trait Claims: Send + Sync {
    fn valid(&self) -> Result<()>;
    /// JSON encoding of the claims (Go: json.Marshal).
    fn to_json(&self) -> Result<Vec<u8>>;
    /// JSON decoding into the claims (Go: json.Unmarshal).
    fn from_json(&mut self, data: &[u8]) -> Result<()>;
}
