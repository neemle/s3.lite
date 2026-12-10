use super::{
    DEFAULT_AUDIT_KAFKA_KVS, DEFAULT_AUDIT_WEBHOOK_KVS, DEFAULT_LOGGER_WEBHOOK_KVS, lookup_config_for_sub_sys,
    new_config, validate_sub_sys_config,
};
use crate::internal::config::{self, KVS};
use crate::internal::logger::target::http;
use crate::internal::logger::{HELP, HELP_KAFKA, HELP_WEBHOOK, set_logger_http, set_logger_http_audit};
use crate::pkg::{env, net};
use s3lite_ctx::Ctx;
use s3lite_kernel::pkg::envname;
use std::time::Duration;

#[path = "config_tests/logger_webhook_settings_cases.rs"]
mod logger_webhook_settings_cases;

#[path = "config_tests/kafka_tests.rs"]
mod kafka_tests;
#[path = "config_tests/legacy_tests.rs"]
mod legacy_tests;

fn insert_settings(scfg: &mut config::Config, subsystem: &str, target: &str, settings: &[(&str, &str)]) {
    let defaults = match subsystem {
        config::LOGGER_WEBHOOK_SUB_SYS => &*DEFAULT_LOGGER_WEBHOOK_KVS,
        config::AUDIT_WEBHOOK_SUB_SYS => &*DEFAULT_AUDIT_WEBHOOK_KVS,
        config::AUDIT_KAFKA_SUB_SYS => &*DEFAULT_AUDIT_KAFKA_KVS,
        _ => panic!("unexpected log subsystem {subsystem}"),
    };
    let mut values = defaults.clone();
    for &(key, value) in settings {
        values.set(key, value);
    }
    scfg.entry(subsystem.into()).or_default().insert(target.into(), values);
}

struct EnvOverrides<'a>(&'a [(&'a str, &'a str)]);

impl<'a> EnvOverrides<'a> {
    fn set(pairs: &'a [(&'a str, &'a str)]) -> Self {
        for &(name, value) in pairs {
            envname::override_var(name, Some(value));
        }
        Self(pairs)
    }
}

impl Drop for EnvOverrides<'_> {
    fn drop(&mut self) {
        for &(name, _) in self.0 {
            envname::drop_override(name);
        }
    }
}
