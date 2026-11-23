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

// What the config and the environment say about the plugin (not validated against the endpoint yet).
pub(super) struct PluginSettings {
    pub(super) url: xnet::URL,
    pub(super) auth_token: String,
    pub(super) role_policy: String,
    pub(super) role_arn: arn::ARN,
}
