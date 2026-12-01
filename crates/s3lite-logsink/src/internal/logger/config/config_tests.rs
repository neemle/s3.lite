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

#[test]
fn logger_webhook_uses_the_named_endpoint_override_and_preserves_stored_settings() {
    let _env = env::lock_set_env();
    let _overrides = EnvOverrides::set(&[(
        "S3LITE_LOGGER_WEBHOOK_ENDPOINT_archive",
        "https://override.example/sink",
    )]);
    let mut scfg = config::Config::default();
    insert_settings(
        &mut scfg,
        config::LOGGER_WEBHOOK_SUB_SYS,
        "archive",
        &[
            ("enable", "on"),
            ("endpoint", "https://stored.example/sink"),
            ("auth_token", "archive-fixture"),
            ("client_cert", "/srv/logs/client.crt"),
            ("client_key", "/srv/logs/client.key"),
            ("proxy", "http://proxy.example"),
            ("queue_dir", "/srv/logs/queue"),
            ("queue_size", "12"),
            ("batch_size", "4"),
            ("max_retry", "2"),
            ("retry_interval", "1m"),
            ("http_timeout", "1s"),
        ],
    );

    let cfg = lookup_config_for_sub_sys(&Ctx::background(), &scfg, config::LOGGER_WEBHOOK_SUB_SYS).unwrap();
    let target = &cfg.http["archive"];

    assert!(cfg.console.enabled);
    assert!(target.enabled);
    assert_eq!(target.name, "logger-archive");
    assert_eq!(
        target.endpoint.as_ref().unwrap().string(),
        "https://override.example/sink"
    );
    assert_eq!(target.auth_token, "archive-fixture");
    assert_eq!(target.client_cert, "/srv/logs/client.crt");
    assert_eq!(target.client_key, "/srv/logs/client.key");
    assert_eq!(target.proxy, "http://proxy.example");
    assert_eq!(target.queue_dir, "/srv/logs/queue");
    assert_eq!((target.queue_size, target.batch_size, target.max_retry), (12, 4, 2));
    assert_eq!(target.retry_intvl, Duration::from_secs(60));
    assert_eq!(target.http_timeout, Duration::from_secs(1));
}

#[test]
fn audit_webhook_default_uses_the_audit_name_and_has_no_proxy() {
    let _env = env::lock_set_env();
    let mut scfg = config::Config::default();
    insert_settings(
        &mut scfg,
        config::AUDIT_WEBHOOK_SUB_SYS,
        config::DEFAULT,
        &[("enable", "on"), ("endpoint", "https://audit.example/entries")],
    );
    for (name, enabled) in [("disabled", "off"), ("malformed", "invalid")] {
        insert_settings(&mut scfg, config::AUDIT_WEBHOOK_SUB_SYS, name, &[("enable", enabled)]);
    }

    let cfg = lookup_config_for_sub_sys(&Ctx::background(), &scfg, config::AUDIT_WEBHOOK_SUB_SYS).unwrap();

    assert!(cfg.http.is_empty());
    assert_eq!(cfg.audit_webhook.len(), 1);
    let target = &cfg.audit_webhook[config::DEFAULT];
    assert_eq!(target.name, "audit-_");
    assert_eq!(
        target.endpoint.as_ref().unwrap().string(),
        "https://audit.example/entries"
    );
    assert_eq!(
        (target.batch_size, target.queue_size, target.max_retry),
        (1, 100_000, 0)
    );
    assert_eq!(target.retry_intvl, Duration::from_secs(3));
    assert_eq!(target.http_timeout, Duration::from_secs(5));
    assert!(target.proxy.is_empty());
}

#[test]
fn legacy_endpoints_take_precedence_and_unusable_endpoints_are_skipped() {
    let _env = env::lock_set_env();
    let _overrides = EnvOverrides::set(&[
        ("S3LITE_LOGGER_HTTP_ENDPOINT", "https://legacy.example/logs"),
        ("S3LITE_LOGGER_HTTP_ENDPOINT_empty", ""),
        ("S3LITE_LOGGER_HTTP_ENDPOINT_bad", "ftp://legacy.example/logs"),
        (
            "S3LITE_AUDIT_LOGGER_HTTP_ENDPOINT_archive",
            "https://legacy.example/audit",
        ),
    ]);
    let mut scfg = config::Config::default();
    insert_settings(
        &mut scfg,
        config::LOGGER_WEBHOOK_SUB_SYS,
        config::DEFAULT,
        &[("enable", "on"), ("endpoint", "https://stored.example/logs")],
    );
    insert_settings(
        &mut scfg,
        config::AUDIT_WEBHOOK_SUB_SYS,
        "archive",
        &[("enable", "on"), ("endpoint", "https://stored.example/audit")],
    );

    let ctx = Ctx::background();
    let logs = lookup_config_for_sub_sys(&ctx, &scfg, config::LOGGER_WEBHOOK_SUB_SYS).unwrap();
    let audits = lookup_config_for_sub_sys(&ctx, &scfg, config::AUDIT_WEBHOOK_SUB_SYS).unwrap();

    assert_eq!(logs.http.len(), 1);
    assert_eq!(
        logs.http[config::DEFAULT].endpoint.as_ref().unwrap().string(),
        "https://legacy.example/logs"
    );
    assert_eq!(audits.audit_webhook.len(), 1);
    assert_eq!(
        audits.audit_webhook["archive"].endpoint.as_ref().unwrap().string(),
        "https://legacy.example/audit"
    );
}

#[test]
fn enabled_webhooks_validate_credentials_and_delivery_options() {
    let _env = env::lock_set_env();
    let ctx = Ctx::background();
    let subsystem = config::LOGGER_WEBHOOK_SUB_SYS;
    let cases = [
        ("unknown_setting", "value", "found invalid keys"),
        (
            "endpoint",
            "ftp://logs.example:21/archive",
            "unexpected scheme found ftp",
        ),
        (
            "client_cert",
            "/srv/logs/client.crt",
            "cert and key must be specified as a pair",
        ),
        ("queue_size", "many", "invalid digit"),
        ("queue_size", "0", "invalid queue_size value"),
        ("batch_size", "many", "invalid digit"),
        ("batch_size", "-1", "invalid batch_size value"),
        ("max_retry", "unlimited", "invalid digit"),
        ("max_retry", "-1", "invalid -1 max_retry"),
        ("retry_interval", "soon", "invalid duration"),
        ("retry_interval", "61s", "maximum allowed value for retry interval"),
        ("http_timeout", "later", "invalid duration"),
        ("http_timeout", "999ms", "minimum value allowed for http_timeout"),
    ];

    for (key, value, message) in cases {
        let mut scfg = config::Config::default();
        insert_settings(
            &mut scfg,
            subsystem,
            "archive",
            &[
                ("enable", "on"),
                ("endpoint", "https://logs.example/archive"),
                (key, value),
            ],
        );
        let error = validate_sub_sys_config(&ctx, &scfg, subsystem).unwrap_err();
        assert!(error.to_string().contains(message), "{key}: {error}");
    }

    let mut scfg = config::Config::default();
    insert_settings(
        &mut scfg,
        subsystem,
        "archive",
        &[("enable", "on"), ("endpoint", "https://logs.example/archive")],
    );
    assert!(validate_sub_sys_config(&ctx, &scfg, subsystem).is_ok());
}

#[test]
fn invalid_audit_webhook_settings_fail_validation() {
    let _env = env::lock_set_env();
    let subsystem = config::AUDIT_WEBHOOK_SUB_SYS;
    let mut config = config::Config::default();
    insert_settings(&mut config, subsystem, "archive", &[
        ("enable", "on"),
        ("endpoint", "https://audit.example/entries"),
        ("queue_size", "0"),
    ]);

    let error = validate_sub_sys_config(&Ctx::background(), &config, subsystem).unwrap_err();

    assert_eq!(error.to_string(), "invalid queue_size value");
}

#[test]
fn unrelated_subsystems_return_empty_logger_settings() {
    let cfg = lookup_config_for_sub_sys(&Ctx::background(), &config::Config::default(), "storage").unwrap();
    assert!(!cfg.console.enabled);
    assert!(cfg.http.is_empty());
    assert!(cfg.audit_webhook.is_empty());
    assert!(cfg.audit_kafka.is_empty());
}

#[test]
fn migration_writes_only_enabled_webhooks_to_their_own_subsystem() {
    let mut scfg = config::Config::default();
    let enabled = http::Config {
        enabled: true,
        endpoint: Some(net::parse_httpurl("https://archive.example/logs").unwrap()),
        auth_token: "migration-fixture".into(),
        ..Default::default()
    };
    set_logger_http(&mut scfg, "archive", enabled.clone());
    set_logger_http_audit(&mut scfg, "archive", enabled);
    set_logger_http(&mut scfg, "disabled", http::Config::default());
    set_logger_http_audit(&mut scfg, "disabled", http::Config::default());

    for subsystem in [config::LOGGER_WEBHOOK_SUB_SYS, config::AUDIT_WEBHOOK_SUB_SYS] {
        assert_eq!(scfg[subsystem].len(), 1);
        let settings: &KVS = &scfg[subsystem]["archive"];
        assert_eq!(settings.get_value("enable"), "on");
        assert_eq!(settings.get_value("endpoint"), "https://archive.example/logs");
        assert_eq!(settings.get_value("auth_token"), "migration-fixture");
    }
}

#[test]
fn log_sink_help_marks_sensitive_and_secret_fields() {
    for webhook_help in [&*HELP, &*HELP_WEBHOOK] {
        let endpoint = webhook_help.0.iter().find(|entry| entry.key == "endpoint").unwrap();
        let token = webhook_help.0.iter().find(|entry| entry.key == "auth_token").unwrap();
        assert!(!endpoint.optional && endpoint.sensitive && !endpoint.secret);
        assert!(token.optional && token.sensitive && token.secret);
    }
    assert!(HELP.0.iter().any(|entry| entry.key == "proxy"));
    assert!(HELP_WEBHOOK.0.iter().all(|entry| entry.key != "proxy"));
    let brokers = HELP_KAFKA.0.iter().find(|entry| entry.key == "brokers").unwrap();
    let password = HELP_KAFKA.0.iter().find(|entry| entry.key == "sasl_password").unwrap();
    assert_eq!(brokers.type_, "csv");
    assert!(!brokers.optional);
    assert!(password.optional && password.sensitive && password.secret);
}

#[test]
fn logger_config_serialization_keeps_the_public_subsystem_names() {
    let original = new_config();
    let json = serde_json::to_value(original).unwrap();

    assert_eq!(json["console"]["enabled"], true);
    for subsystem in ["http", "audit", "audit_kafka"] {
        assert_eq!(json[subsystem], serde_json::json!({}));
    }
    let cfg = serde_json::from_value::<super::Config>(json).unwrap();
    assert!(cfg.console.enabled);
    assert!(cfg.http.is_empty());
    assert!(cfg.audit_webhook.is_empty());
    assert!(cfg.audit_kafka.is_empty());
}
