use super::{EnvOverrides, insert_settings};
use crate::internal::config;
use crate::internal::logger::{lookup_config_for_sub_sys, validate_sub_sys_config};
use crate::pkg::{env, net};
use s3lite_ctx::Ctx;

#[test]
fn kafka_lookup_preserves_brokers_authentication_and_queue_settings() {
    let _env = env::lock_set_env();
    let _overrides = EnvOverrides::set(&[("S3LITE_AUDIT_KAFKA_TOPIC_compliance", "audit-primary")]);
    let mut scfg = config::Config::default();
    insert_settings(&mut scfg, config::AUDIT_KAFKA_SUB_SYS, "disabled", &[("enable", "off")]);
    insert_settings(
        &mut scfg,
        config::AUDIT_KAFKA_SUB_SYS,
        "compliance",
        &[
            ("enable", "on"),
            ("brokers", "broker-a.example:9092,broker-b.example:9093"),
            ("topic", "audit-fallback"),
            ("version", "2.8.0"),
            ("sasl", "on"),
            ("sasl_username", "archiver"),
            ("sasl_password", "fixture"),
            ("sasl_mechanism", "sha256"),
            ("tls", "on"),
            ("tls_skip_verify", "on"),
            ("tls_client_auth", "3"),
            ("client_tls_cert", "/srv/logs/kafka.crt"),
            ("client_tls_key", "/srv/logs/kafka.key"),
            ("queue_dir", "/srv/logs/kafka-queue"),
            ("queue_size", "16"),
        ],
    );

    let cfg = lookup_config_for_sub_sys(&Ctx::background(), &scfg, config::AUDIT_KAFKA_SUB_SYS).unwrap();

    assert_eq!(cfg.audit_kafka.len(), 1);
    let target = &cfg.audit_kafka["compliance"];
    assert_eq!(
        target.brokers.iter().map(net::Host::string).collect::<Vec<_>>(),
        ["broker-a.example:9092", "broker-b.example:9093"]
    );
    assert_eq!(target.topic, "audit-primary");
    assert_eq!(target.version, "2.8.0");
    assert!(target.tls.enable);
    assert!(target.tls.skip_verify);
    assert_eq!(target.tls.client_auth, 3);
    assert_eq!(target.tls.client_tls_cert, "/srv/logs/kafka.crt");
    assert_eq!(target.tls.client_tls_key, "/srv/logs/kafka.key");
    assert!(target.sasl.enable);
    assert_eq!(target.sasl.user, "archiver");
    assert_eq!(target.sasl.password, "fixture");
    assert_eq!(target.sasl.mechanism, "sha256");
    assert_eq!(target.queue_dir, "/srv/logs/kafka-queue");
    assert_eq!(target.queue_size, 16);
}

#[test]
fn enabled_kafka_targets_reject_missing_brokers_and_invalid_numeric_settings() {
    let _env = env::lock_set_env();
    let ctx = Ctx::background();
    let subsystem = config::AUDIT_KAFKA_SUB_SYS;
    let cases = [
        ("enable", "sometimes", "invalid syntax"),
        ("brokers", "", "brokers' cannot be empty"),
        ("brokers", "broker.example,", "invalid argument"),
        ("tls_client_auth", "required", "invalid digit"),
        ("queue_size", "many", "invalid digit"),
        ("queue_size", "0", "invalid queue_size value"),
    ];

    for (key, value, message) in cases {
        let mut scfg = config::Config::default();
        insert_settings(
            &mut scfg,
            subsystem,
            "compliance",
            &[("enable", "on"), ("brokers", "broker.example:9092"), (key, value)],
        );

        let error = validate_sub_sys_config(&ctx, &scfg, subsystem).unwrap_err();
        assert!(error.to_string().contains(message), "{key}: {error}");
    }
}
