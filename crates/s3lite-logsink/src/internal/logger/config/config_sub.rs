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
use crate::internal::logger::config::config_webhook::{legacy_audit_webhook_config, legacy_logger_webhook_config, lookup_audit_kafka_config, lookup_audit_webhook_config, lookup_logger_webhook_config};
use crate::internal::logger::config::config::Config;

pub(super) fn parse_http_timeout(value: &str) -> Result<Duration> {
    let http_timeout_val = parse_signed_duration(value)?;
    if http_timeout_val < SignedDuration(1_000_000_000) {
        return Err(anyhow!("minimum value allowed for http_timeout is '1s': {http_timeout_val}"));
    }
    Ok(http_timeout_val.to_std())
}

// LookupConfigForSubSys - lookup logger config, override with ENVs if set, for the given sub-system
pub fn lookup_config_for_sub_sys(ctx: &Ctx, scfg: &config::Config, sub_sys: &str) -> Result<Config> {
    let mut cfg = Config::default();
    if sub_sys == config::LOGGER_WEBHOOK_SUB_SYS {
        cfg = legacy_logger_webhook_config(ctx);
        cfg = lookup_logger_webhook_config(scfg, cfg)?;
    } else if sub_sys == config::AUDIT_WEBHOOK_SUB_SYS {
        cfg = legacy_audit_webhook_config(ctx);
        cfg = lookup_audit_webhook_config(scfg, cfg)?;
    } else if sub_sys == config::AUDIT_KAFKA_SUB_SYS {
        cfg.audit_kafka = HashMap::new();
        cfg = lookup_audit_kafka_config(scfg, cfg)?;
    }
    Ok(cfg)
}

// ValidateSubSysConfig - validates logger related config of given sub-system
pub fn validate_sub_sys_config(ctx: &Ctx, scfg: &config::Config, sub_sys: &str) -> Result<()> {
    // Lookup for legacy environment variables first
    lookup_config_for_sub_sys(ctx, scfg, sub_sys)?;
    Ok(())
}
