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
use crate::internal::logger::config::config_webhook::kv;
use crate::internal::logger::config::webhook_env::WebhookEnv;
use crate::internal::logger::config::webhook_spec::WebhookSpec;

// Audit/Logger constants
pub(crate) const ENDPOINT: &str = "endpoint";

pub(crate) const AUTH_TOKEN: &str = "auth_token";

pub(crate) const CLIENT_CERT: &str = "client_cert";

pub(crate) const CLIENT_KEY: &str = "client_key";

pub(crate) const BATCH_SIZE: &str = "batch_size";

pub(crate) const QUEUE_SIZE: &str = "queue_size";

pub(crate) const QUEUE_DIR: &str = "queue_dir";

pub(crate) const MAX_RETRY: &str = "max_retry";

pub(crate) const RETRY_INTERVAL: &str = "retry_interval";

pub(crate) const PROXY: &str = "proxy";

pub(crate) const HTTP_TIMEOUT: &str = "http_timeout";

pub(crate) const KAFKA_BROKERS: &str = "brokers";

pub(crate) const KAFKA_TOPIC: &str = "topic";

pub(crate) const KAFKA_TLS: &str = "tls";

pub(crate) const KAFKA_TLS_SKIP_VERIFY: &str = "tls_skip_verify";

pub(crate) const KAFKA_TLS_CLIENT_AUTH: &str = "tls_client_auth";

pub(crate) const KAFKA_SASL: &str = "sasl";

pub(crate) const KAFKA_SASL_USERNAME: &str = "sasl_username";

pub(crate) const KAFKA_SASL_PASSWORD: &str = "sasl_password";

pub(crate) const KAFKA_SASL_MECHANISM: &str = "sasl_mechanism";

pub(crate) const KAFKA_CLIENT_TLS_CERT: &str = "client_tls_cert";

pub(crate) const KAFKA_CLIENT_TLS_KEY: &str = "client_tls_key";

pub(crate) const KAFKA_VERSION: &str = "version";

pub(crate) const KAFKA_QUEUE_DIR: &str = "queue_dir";

pub(crate) const KAFKA_QUEUE_SIZE: &str = "queue_size";

pub(crate) const ENV_LOGGER_WEBHOOK_ENABLE: &str = "S3LITE_LOGGER_WEBHOOK_ENABLE";

pub(crate) const ENV_LOGGER_WEBHOOK_ENDPOINT: &str = "S3LITE_LOGGER_WEBHOOK_ENDPOINT";

pub(crate) const ENV_LOGGER_WEBHOOK_AUTH_TOKEN: &str = "S3LITE_LOGGER_WEBHOOK_AUTH_TOKEN";

pub(crate) const ENV_LOGGER_WEBHOOK_CLIENT_CERT: &str = "S3LITE_LOGGER_WEBHOOK_CLIENT_CERT";

pub(crate) const ENV_LOGGER_WEBHOOK_CLIENT_KEY: &str = "S3LITE_LOGGER_WEBHOOK_CLIENT_KEY";

pub(crate) const ENV_LOGGER_WEBHOOK_PROXY: &str = "S3LITE_LOGGER_WEBHOOK_PROXY";

pub(crate) const ENV_LOGGER_WEBHOOK_BATCH_SIZE: &str = "S3LITE_LOGGER_WEBHOOK_BATCH_SIZE";

pub(crate) const ENV_LOGGER_WEBHOOK_QUEUE_SIZE: &str = "S3LITE_LOGGER_WEBHOOK_QUEUE_SIZE";

pub(crate) const ENV_LOGGER_WEBHOOK_QUEUE_DIR: &str = "S3LITE_LOGGER_WEBHOOK_QUEUE_DIR";

pub(crate) const ENV_LOGGER_WEBHOOK_MAX_RETRY: &str = "S3LITE_LOGGER_WEBHOOK_MAX_RETRY";

pub(crate) const ENV_LOGGER_WEBHOOK_RETRY_INTERVAL: &str = "S3LITE_LOGGER_WEBHOOK_RETRY_INTERVAL";

pub(crate) const ENV_LOGGER_WEBHOOK_HTTP_TIMEOUT: &str = "S3LITE_LOGGER_WEBHOOK_HTTP_TIMEOUT";

pub(crate) const ENV_AUDIT_WEBHOOK_ENABLE: &str = "S3LITE_AUDIT_WEBHOOK_ENABLE";

pub(crate) const ENV_AUDIT_WEBHOOK_ENDPOINT: &str = "S3LITE_AUDIT_WEBHOOK_ENDPOINT";

pub(crate) const ENV_AUDIT_WEBHOOK_AUTH_TOKEN: &str = "S3LITE_AUDIT_WEBHOOK_AUTH_TOKEN";

pub(crate) const ENV_AUDIT_WEBHOOK_CLIENT_CERT: &str = "S3LITE_AUDIT_WEBHOOK_CLIENT_CERT";

pub(crate) const ENV_AUDIT_WEBHOOK_CLIENT_KEY: &str = "S3LITE_AUDIT_WEBHOOK_CLIENT_KEY";

pub(crate) const ENV_AUDIT_WEBHOOK_BATCH_SIZE: &str = "S3LITE_AUDIT_WEBHOOK_BATCH_SIZE";

pub(crate) const ENV_AUDIT_WEBHOOK_QUEUE_SIZE: &str = "S3LITE_AUDIT_WEBHOOK_QUEUE_SIZE";

pub(crate) const ENV_AUDIT_WEBHOOK_QUEUE_DIR: &str = "S3LITE_AUDIT_WEBHOOK_QUEUE_DIR";

pub(crate) const ENV_AUDIT_WEBHOOK_MAX_RETRY: &str = "S3LITE_AUDIT_WEBHOOK_MAX_RETRY";

pub(crate) const ENV_AUDIT_WEBHOOK_RETRY_INTERVAL: &str = "S3LITE_AUDIT_WEBHOOK_RETRY_INTERVAL";

pub(crate) const ENV_AUDIT_WEBHOOK_HTTP_TIMEOUT: &str = "S3LITE_AUDIT_WEBHOOK_HTTP_TIMEOUT";

pub(crate) const ENV_KAFKA_ENABLE: &str = "S3LITE_AUDIT_KAFKA_ENABLE";

pub(crate) const ENV_KAFKA_BROKERS: &str = "S3LITE_AUDIT_KAFKA_BROKERS";

pub(crate) const ENV_KAFKA_TOPIC: &str = "S3LITE_AUDIT_KAFKA_TOPIC";

pub(crate) const ENV_KAFKA_TLS: &str = "S3LITE_AUDIT_KAFKA_TLS";

pub(crate) const ENV_KAFKA_TLS_SKIP_VERIFY: &str = "S3LITE_AUDIT_KAFKA_TLS_SKIP_VERIFY";

pub(crate) const ENV_KAFKA_TLS_CLIENT_AUTH: &str = "S3LITE_AUDIT_KAFKA_TLS_CLIENT_AUTH";

pub(crate) const ENV_KAFKA_SASL_ENABLE: &str = "S3LITE_AUDIT_KAFKA_SASL";

pub(crate) const ENV_KAFKA_SASL_USERNAME: &str = "S3LITE_AUDIT_KAFKA_SASL_USERNAME";

pub(crate) const ENV_KAFKA_SASL_PASSWORD: &str = "S3LITE_AUDIT_KAFKA_SASL_PASSWORD";

pub(crate) const ENV_KAFKA_SASL_MECHANISM: &str = "S3LITE_AUDIT_KAFKA_SASL_MECHANISM";

pub(crate) const ENV_KAFKA_CLIENT_TLS_CERT: &str = "S3LITE_AUDIT_KAFKA_CLIENT_TLS_CERT";

pub(crate) const ENV_KAFKA_CLIENT_TLS_KEY: &str = "S3LITE_AUDIT_KAFKA_CLIENT_TLS_KEY";

pub(crate) const ENV_KAFKA_VERSION: &str = "S3LITE_AUDIT_KAFKA_VERSION";

pub(crate) const ENV_KAFKA_QUEUE_DIR: &str = "S3LITE_AUDIT_KAFKA_QUEUE_DIR";

pub(crate) const ENV_KAFKA_QUEUE_SIZE: &str = "S3LITE_AUDIT_KAFKA_QUEUE_SIZE";

pub(crate) const LOGGER_TARGET_NAME_PREFIX: &str = "logger-";

pub(crate) const AUDIT_TARGET_NAME_PREFIX: &str = "audit-";

// Default KVS for loggerHTTP and loggerAuditHTTP
pub static DEFAULT_LOGGER_WEBHOOK_KVS: LazyLock<KVS> = LazyLock::new(|| {
    KVS(vec![
        kv(config::ENABLE, config::ENABLE_OFF),
        kv(ENDPOINT, ""),
        kv(AUTH_TOKEN, ""),
        kv(CLIENT_CERT, ""),
        kv(CLIENT_KEY, ""),
        kv(PROXY, ""),
        kv(BATCH_SIZE, "1"),
        kv(QUEUE_SIZE, "100000"),
        kv(QUEUE_DIR, ""),
        kv(MAX_RETRY, "0"),
        kv(RETRY_INTERVAL, "3s"),
        kv(HTTP_TIMEOUT, "5s"),
    ])
});

pub static DEFAULT_AUDIT_WEBHOOK_KVS: LazyLock<KVS> = LazyLock::new(|| {
    KVS(vec![
        kv(config::ENABLE, config::ENABLE_OFF),
        kv(ENDPOINT, ""),
        kv(AUTH_TOKEN, ""),
        kv(CLIENT_CERT, ""),
        kv(CLIENT_KEY, ""),
        kv(BATCH_SIZE, "1"),
        kv(QUEUE_SIZE, "100000"),
        kv(QUEUE_DIR, ""),
        kv(MAX_RETRY, "0"),
        kv(RETRY_INTERVAL, "3s"),
        kv(HTTP_TIMEOUT, "5s"),
    ])
});

pub static DEFAULT_AUDIT_KAFKA_KVS: LazyLock<KVS> = LazyLock::new(|| {
    KVS(vec![
        kv(config::ENABLE, config::ENABLE_OFF),
        kv(KAFKA_TOPIC, ""),
        kv(KAFKA_BROKERS, ""),
        kv(KAFKA_SASL_USERNAME, ""),
        kv(KAFKA_SASL_PASSWORD, ""),
        kv(KAFKA_SASL_MECHANISM, "plain"),
        kv(KAFKA_CLIENT_TLS_CERT, ""),
        kv(KAFKA_CLIENT_TLS_KEY, ""),
        kv(KAFKA_TLS_CLIENT_AUTH, "0"),
        kv(KAFKA_SASL, config::ENABLE_OFF),
        kv(KAFKA_TLS, config::ENABLE_OFF),
        kv(KAFKA_TLS_SKIP_VERIFY, config::ENABLE_OFF),
        kv(KAFKA_VERSION, ""),
        kv(QUEUE_SIZE, "100000"),
        kv(QUEUE_DIR, ""),
    ])
});

pub(super) const LOGGER_WEBHOOK: WebhookSpec = WebhookSpec {
    sub_sys: config::LOGGER_WEBHOOK_SUB_SYS,
    name_prefix: LOGGER_TARGET_NAME_PREFIX,
    env: WebhookEnv {
        enable: ENV_LOGGER_WEBHOOK_ENABLE,
        endpoint: ENV_LOGGER_WEBHOOK_ENDPOINT,
        client_cert: ENV_LOGGER_WEBHOOK_CLIENT_CERT,
        client_key: ENV_LOGGER_WEBHOOK_CLIENT_KEY,
        queue_size: ENV_LOGGER_WEBHOOK_QUEUE_SIZE,
        batch_size: ENV_LOGGER_WEBHOOK_BATCH_SIZE,
        max_retry: ENV_LOGGER_WEBHOOK_MAX_RETRY,
        retry_interval: ENV_LOGGER_WEBHOOK_RETRY_INTERVAL,
        http_timeout: ENV_LOGGER_WEBHOOK_HTTP_TIMEOUT,
        auth_token: ENV_LOGGER_WEBHOOK_AUTH_TOKEN,
        queue_dir: ENV_LOGGER_WEBHOOK_QUEUE_DIR,
        proxy: Some(ENV_LOGGER_WEBHOOK_PROXY),
    },
};

pub(super) const AUDIT_WEBHOOK: WebhookSpec = WebhookSpec {
    sub_sys: config::AUDIT_WEBHOOK_SUB_SYS,
    name_prefix: AUDIT_TARGET_NAME_PREFIX,
    env: WebhookEnv {
        enable: ENV_AUDIT_WEBHOOK_ENABLE,
        endpoint: ENV_AUDIT_WEBHOOK_ENDPOINT,
        client_cert: ENV_AUDIT_WEBHOOK_CLIENT_CERT,
        client_key: ENV_AUDIT_WEBHOOK_CLIENT_KEY,
        queue_size: ENV_AUDIT_WEBHOOK_QUEUE_SIZE,
        batch_size: ENV_AUDIT_WEBHOOK_BATCH_SIZE,
        max_retry: ENV_AUDIT_WEBHOOK_MAX_RETRY,
        retry_interval: ENV_AUDIT_WEBHOOK_RETRY_INTERVAL,
        http_timeout: ENV_AUDIT_WEBHOOK_HTTP_TIMEOUT,
        auth_token: ENV_AUDIT_WEBHOOK_AUTH_TOKEN,
        queue_dir: ENV_AUDIT_WEBHOOK_QUEUE_DIR,
        proxy: None,
    },
};
