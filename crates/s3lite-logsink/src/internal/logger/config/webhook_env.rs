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

// Names of the ENVs that override the settings of one webhook sub-system.
pub(super) struct WebhookEnv {
    pub(super) enable: &'static str,
    pub(super) endpoint: &'static str,
    pub(super) client_cert: &'static str,
    pub(super) client_key: &'static str,
    pub(super) queue_size: &'static str,
    pub(super) batch_size: &'static str,
    pub(super) max_retry: &'static str,
    pub(super) retry_interval: &'static str,
    pub(super) http_timeout: &'static str,
    pub(super) auth_token: &'static str,
    pub(super) queue_dir: &'static str,
    // only the logger webhook has a proxy setting
    pub(super) proxy: Option<&'static str>,
}
