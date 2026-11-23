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

// Args for authentication plugin.
#[derive(Clone, Default)]
pub struct Args {
    pub url: Option<xnet::URL>,
    pub auth_token: String,
    pub transport: Option<reqwest::Client>,
    pub close_resp_fn: Option<Arc<dyn Fn(reqwest::Response) + Send + Sync>>,

    pub role_policy: String,
    pub role_arn: arn::ARN,
}
