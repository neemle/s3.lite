use crate::pkg::net as xnet;
use crate::internal::logger::legacy::{LEGACY_ENV_AUDIT_LOGGER_HTTP_ENDPOINT, LEGACY_ENV_LOGGER_HTTP_ENDPOINT};
use s3lite_ctx::Ctx;
use s3lite_logger::internal::logger::log_once_if;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::LazyLock;
use crate::internal::config;
use crate::internal::config::{KV, KVS};
use crate::internal::logger::target::{http, kafka};
use crate::pkg::env;
use std::time::Duration;
use s3lite_time::{SignedDuration, parse_signed_duration};
use crate::internal::logger::config::console::Console;

// Config console and http logger targets
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    #[serde(rename = "console")]
    pub console: Console,
    #[serde(rename = "http")]
    pub http: HashMap<String, http::Config>,
    #[serde(rename = "audit")]
    pub audit_webhook: HashMap<String, http::Config>,
    #[serde(rename = "audit_kafka")]
    pub audit_kafka: HashMap<String, kafka::Config>,
}
