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

// Authentication Plugin config and env variables
pub const URL: &str = "url";

pub(crate) const AUTH_TOKEN: &str = "auth_token";

pub(crate) const ROLE_POLICY: &str = "role_policy";

pub(crate) const ROLE_ID: &str = "role_id";

pub(crate) const ENV_IDENTITY_PLUGIN_URL: &str = "S3LITE_IDENTITY_PLUGIN_URL";

pub(crate) const ENV_IDENTITY_PLUGIN_AUTH_TOKEN: &str = "S3LITE_IDENTITY_PLUGIN_AUTH_TOKEN";

pub(crate) const ENV_IDENTITY_PLUGIN_ROLE_POLICY: &str = "S3LITE_IDENTITY_PLUGIN_ROLE_POLICY";

pub(crate) const ENV_IDENTITY_PLUGIN_ROLE_ID: &str = "S3LITE_IDENTITY_PLUGIN_ROLE_ID";

// DefaultKVS - default config for AuthN plugin config
pub static DEFAULT_KVS: LazyLock<KVS> = LazyLock::new(|| {
    KVS(vec![
        KV {
            key: URL.to_string(),
            value: String::new(),
            ..Default::default()
        },
        KV {
            key: AUTH_TOKEN.to_string(),
            value: String::new(),
            ..Default::default()
        },
        KV {
            key: ROLE_POLICY.to_string(),
            value: String::new(),
            ..Default::default()
        },
        KV {
            key: ROLE_ID.to_string(),
            value: String::new(),
            ..Default::default()
        },
    ])
});

pub(crate) static DEFAULT_HELP_POSTFIX: LazyLock<Box<dyn Fn(&str) -> String + Send + Sync>> =
    LazyLock::new(|| Box::new(|key: &str| config::default_help_postfix(&DEFAULT_KVS, key)));

// Help for Identity Plugin
pub static HELP: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        HelpKV {
            key: URL.to_string(),
            description: format!(
                "{}{}",
                r#"plugin hook endpoint (HTTP(S)) e.g. "http://localhost:8181/path/to/endpoint""#,
                DEFAULT_HELP_POSTFIX(URL)
            ),
            type_: "url".to_string(),
            ..Default::default()
        },
        HelpKV {
            key: AUTH_TOKEN.to_string(),
            description: format!("{}{}", "authorization token for plugin hook endpoint", DEFAULT_HELP_POSTFIX(AUTH_TOKEN)),
            optional: true,
            type_: "string".to_string(),
            sensitive: true,
            secret: true,
            ..Default::default()
        },
        HelpKV {
            key: ROLE_POLICY.to_string(),
            description: format!("{}{}", "policies to apply for plugin authorized users", DEFAULT_HELP_POSTFIX(ROLE_POLICY)),
            type_: "string".to_string(),
            ..Default::default()
        },
        HelpKV {
            key: ROLE_ID.to_string(),
            description: format!("{}{}", "unique ID to generate the ARN", DEFAULT_HELP_POSTFIX(ROLE_ID)),
            optional: true,
            type_: "string".to_string(),
            ..Default::default()
        },
        HelpKV {
            key: config::COMMENT.to_string(),
            description: config::DEFAULT_COMMENT.to_string(),
            optional: true,
            type_: "sentence".to_string(),
            ..Default::default()
        },
    ])
});

pub(crate) const MIN_VALIDITY_DURATION_SECONDS: i64 = 900;

pub(crate) const MAX_VALIDITY_DURATION_SECONDS: i64 = 365 * 24 * 3600;

pub(crate) const HEALTH_CHECK_INTERVAL: Duration = Duration::from_secs(60);

pub(crate) const HEALTH_CHECK_TIMEOUT: Duration = Duration::from_secs(5);
