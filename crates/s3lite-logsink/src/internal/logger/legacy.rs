//! PORT OF go-src/internal/logger/legacy.go (74 lines)
#![warn(unused_must_use)]
use crate::internal::logger::config::{AUTH_TOKEN, ENDPOINT};
use s3lite_logger::internal::logger::LogSink;
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;

use crate::internal::config;
use crate::internal::config::{KV, KVS};
use crate::internal::logger::target::http;

// Legacy envs
pub(crate) const LEGACY_ENV_AUDIT_LOGGER_HTTP_ENDPOINT: &str = "S3LITE_AUDIT_LOGGER_HTTP_ENDPOINT";
pub(crate) const LEGACY_ENV_LOGGER_HTTP_ENDPOINT: &str = "S3LITE_LOGGER_HTTP_ENDPOINT";

// SetLoggerHTTPAudit - helper for migrating older config to newer KV format.
pub fn set_logger_http_audit(scfg: &mut config::Config, k: &str, args: http::Config) {
    if !args.enabled {
        // Do not enable audit targets, if not enabled
        return;
    }
    scfg.entry(config::AUDIT_WEBHOOK_SUB_SYS.to_string()).or_default().insert(
        k.to_string(),
        KVS(vec![
            KV {
                key: config::ENABLE.to_string(),
                value: config::ENABLE_ON.to_string(),
                ..Default::default()
            },
            KV {
                key: ENDPOINT.to_string(),
                value: args.endpoint.as_ref().map(s3lite_kernel::domain::kernel::net::URL::string).unwrap_or_default(),
                ..Default::default()
            },
            KV {
                key: AUTH_TOKEN.to_string(),
                value: args.auth_token,
                ..Default::default()
            },
        ]),
    );
}

// SetLoggerHTTP helper for migrating older config to newer KV format.
pub fn set_logger_http(scfg: &mut config::Config, k: &str, args: http::Config) {
    if !args.enabled {
        // Do not enable logger http targets, if not enabled
        return;
    }

    scfg.entry(config::LOGGER_WEBHOOK_SUB_SYS.to_string()).or_default().insert(
        k.to_string(),
        KVS(vec![
            KV {
                key: config::ENABLE.to_string(),
                value: config::ENABLE_ON.to_string(),
                ..Default::default()
            },
            KV {
                key: ENDPOINT.to_string(),
                value: args.endpoint.as_ref().map(s3lite_kernel::domain::kernel::net::URL::string).unwrap_or_default(),
                ..Default::default()
            },
            KV {
                key: AUTH_TOKEN.to_string(),
                value: args.auth_token,
                ..Default::default()
            },
        ]),
    );
}
