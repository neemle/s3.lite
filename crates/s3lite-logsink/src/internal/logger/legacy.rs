//! PORT OF go-src/internal/logger/legacy.go (74 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::internal::config;
use crate::internal::config::{KV, KVS};
use crate::internal::logger::target::http;

// Legacy envs
pub const legacyEnvAuditLoggerHTTPEndpoint: &str = "S3LITE_AUDIT_LOGGER_HTTP_ENDPOINT";
pub const legacyEnvLoggerHTTPEndpoint: &str = "S3LITE_LOGGER_HTTP_ENDPOINT";

// SetLoggerHTTPAudit - helper for migrating older config to newer KV format.
pub fn SetLoggerHTTPAudit(scfg: &mut config::Config, k: &str, args: http::Config) {
    if !args.Enabled {
        // Do not enable audit targets, if not enabled
        return;
    }
    scfg.entry(config::AuditWebhookSubSys.to_string()).or_default().insert(
        k.to_string(),
        KVS(vec![
            KV {
                Key: config::Enable.to_string(),
                Value: config::EnableOn.to_string(),
                ..Default::default()
            },
            KV {
                Key: Endpoint.to_string(),
                Value: args.Endpoint.as_ref().map(s3lite_kernel::domain::kernel::net::URL::String).unwrap_or_default(),
                ..Default::default()
            },
            KV {
                Key: AuthToken.to_string(),
                Value: args.AuthToken.clone(),
                ..Default::default()
            },
        ]),
    );
}

// SetLoggerHTTP helper for migrating older config to newer KV format.
pub fn SetLoggerHTTP(scfg: &mut config::Config, k: &str, args: http::Config) {
    if !args.Enabled {
        // Do not enable logger http targets, if not enabled
        return;
    }

    scfg.entry(config::LoggerWebhookSubSys.to_string()).or_default().insert(
        k.to_string(),
        KVS(vec![
            KV {
                Key: config::Enable.to_string(),
                Value: config::EnableOn.to_string(),
                ..Default::default()
            },
            KV {
                Key: Endpoint.to_string(),
                Value: args.Endpoint.as_ref().map(s3lite_kernel::domain::kernel::net::URL::String).unwrap_or_default(),
                ..Default::default()
            },
            KV {
                Key: AuthToken.to_string(),
                Value: args.AuthToken.clone(),
                ..Default::default()
            },
        ]),
    );
}
