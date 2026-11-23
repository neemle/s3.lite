use crate::pkg::net as xnet;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use base64::Engine;
use chrono::DurationRound;
use sha1::Digest;
use tokio_util::sync::CancellationToken;
use crate::internal::{arn, config};
use crate::internal::config::endpoint::EndpointProbe;
use crate::internal::config::{HelpKV, HelpKVS, KV, KVS};
use crate::pkg::env;
use anyhow::anyhow;
use std::time::Duration;

// AuthNSuccessResponse - represents the response from the authentication plugin
// service.
#[derive(Serialize, Deserialize, Clone, Default)]
pub struct AuthNSuccessResponse {
    #[serde(rename = "user")]
    pub user: String,
    #[serde(rename = "maxValiditySeconds")]
    pub max_validity_seconds: i64,
    #[serde(rename = "claims")]
    pub claims: HashMap<String, serde_json::Value>,
}
