//! The logger sub-system configuration: defaults, store + environment lookup, validation errors.
use crate::it_tests::common::{clean, ctx, env_with, scfg};
use s3lite_config::internal::config;
use crate::internal::logger as logger;
use std::time::Duration;

fn pairs(kvs: &config::KVS) -> Vec<(String, String)> {
    kvs.0.iter().map(|kv| (kv.key.clone(), kv.value.clone())).collect()
}

fn webhook<'a>(extra: &[(&'a str, &str)]) -> Vec<(&'a str, String)> {
    let mut settings: Vec<(&'a str, String)> = vec![("enable", "on".into()), ("endpoint", "http://logs.local:8080/ingest".into())];
    for (k, value) in extra {
        settings.retain(|(kk, _)| kk != k);
        settings.push((k, value.to_string()));
    }
    settings
}

fn lookup(sub: &str, kv: &[(&str, String)]) -> anyhow::Result<logger::Config> {
    let owned: Vec<(&str, &str)> = kv.iter().map(|(k, value)| (*k, value.as_str())).collect();
    logger::lookup_config_for_sub_sys(&ctx(), &scfg(sub, config::DEFAULT, &owned), sub)
}

#[test]
fn the_default_key_value_sets_list_every_key_with_its_default() {
    let w = pairs(&logger::DEFAULT_LOGGER_WEBHOOK_KVS);
    let keys: Vec<&str> = w.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(keys, ["enable", "endpoint", "auth_token", "client_cert", "client_key", "proxy", "batch_size", "queue_size", "queue_dir", "max_retry", "retry_interval", "http_timeout"]);
    let get = |k: &str| w.iter().find(|(kk, _)| kk == k).unwrap().1.clone();
    assert_eq!((get("enable").as_str(), get("batch_size").as_str(), get("queue_size").as_str()), ("off", "1", "100000"));
    assert_eq!((get("max_retry").as_str(), get("retry_interval").as_str(), get("http_timeout").as_str()), ("0", "3s", "5s"));
    let audit = pairs(&logger::DEFAULT_AUDIT_WEBHOOK_KVS);
    assert!(audit.iter().all(|(k, _)| k != "proxy"), "the audit webhook has no proxy key");
    assert_eq!(audit.len(), w.len() - 1);
    let kafka = pairs(&logger::DEFAULT_AUDIT_KAFKA_KVS);
    let kget = |k: &str| kafka.iter().find(|(kk, _)| kk == k).unwrap().1.clone();
    assert_eq!((kget("sasl_mechanism").as_str(), kget("tls_client_auth").as_str(), kget("queue_size").as_str()), ("plain", "0", "100000"));
}

#[test]
fn new_config_has_the_console_target_on_and_nothing_else() {
    let config = logger::new_config();
    assert!(config.console.enabled);
    assert!(config.http.is_empty() && config.audit_webhook.is_empty() && config.audit_kafka.is_empty());
}

#[test]
fn an_enabled_webhook_becomes_a_logger_target_with_the_defaults_filled_in() {
    let _e = clean();
    let resolved = lookup(config::LOGGER_WEBHOOK_SUB_SYS, &webhook(&[("auth_token", "Bearer t".into())])).unwrap();
    let http = &resolved.http["_"];
    assert!(http.enabled);
    assert_eq!(http.name, "logger-_");
    assert_eq!(http.endpoint.as_ref().unwrap().string(), "http://logs.local:8080/ingest");
    assert_eq!(http.auth_token, "Bearer t");
    assert_eq!((http.batch_size, http.queue_size, http.max_retry), (1, 100000, 0));
    assert_eq!((http.retry_intvl, http.http_timeout), (Duration::from_secs(3), Duration::from_secs(5)));
    assert!(resolved.audit_webhook.is_empty() && resolved.audit_kafka.is_empty());
}

#[test]
fn a_disabled_or_unparsable_enable_value_skips_the_target() {
    let _e = clean();
    assert!(lookup(config::LOGGER_WEBHOOK_SUB_SYS, &webhook(&[("enable", "off".into())])).unwrap().http.is_empty());
    assert!(lookup(config::LOGGER_WEBHOOK_SUB_SYS, &webhook(&[("enable", "maybe".into())])).unwrap().http.is_empty());
}

#[test]
fn environment_variables_override_the_stored_values() {
    let _e = env_with(&[
        ("S3LITE_LOGGER_WEBHOOK_ENDPOINT", "http://env.local/in"),
        ("S3LITE_LOGGER_WEBHOOK_BATCH_SIZE", "10"),
        ("S3LITE_LOGGER_WEBHOOK_HTTP_TIMEOUT", "9s"),
    ]);
    let resolved = lookup(config::LOGGER_WEBHOOK_SUB_SYS, &webhook(&[])).unwrap();
    let http = &resolved.http["_"];
    assert_eq!(http.endpoint.as_ref().unwrap().string(), "http://env.local/in");
    assert_eq!((http.batch_size, http.http_timeout), (10, Duration::from_secs(9)));
}

#[test]
fn a_target_that_only_exists_in_the_environment_is_found() {
    let _e = env_with(&[("S3LITE_LOGGER_WEBHOOK_ENABLE_T1", "on"), ("S3LITE_LOGGER_WEBHOOK_ENDPOINT_T1", "http://t1.local/x")]);
    let config_for_sub_sys = logger::lookup_config_for_sub_sys(&ctx(), &config::Config::default(), config::LOGGER_WEBHOOK_SUB_SYS).unwrap();
    assert_eq!(config_for_sub_sys.http.keys().collect::<Vec<_>>(), vec!["T1"]);
    assert_eq!(config_for_sub_sys.http["T1"].name, "logger-T1");
}

#[test]
fn the_legacy_endpoint_variables_enable_a_default_and_a_named_target() {
    let _e = env_with(&[("S3LITE_LOGGER_HTTP_ENDPOINT", "http://legacy.local/a"), ("S3LITE_LOGGER_HTTP_ENDPOINT_NAMED", "http://legacy.local/b")]);
    let config_for_sub_sys = logger::lookup_config_for_sub_sys(&ctx(), &config::Config::default(), config::LOGGER_WEBHOOK_SUB_SYS).unwrap();
    assert_eq!(config_for_sub_sys.http["_"].endpoint.as_ref().unwrap().string(), "http://legacy.local/a");
    assert_eq!(config_for_sub_sys.http["NAMED"].endpoint.as_ref().unwrap().string(), "http://legacy.local/b");
    assert!(config_for_sub_sys.http["_"].enabled && config_for_sub_sys.http["NAMED"].enabled);
}

#[test]
fn a_legacy_target_wins_over_the_stored_one_of_the_same_name() {
    let _e = env_with(&[("S3LITE_LOGGER_HTTP_ENDPOINT", "http://legacy.local/a")]);
    let resolved = lookup(config::LOGGER_WEBHOOK_SUB_SYS, &webhook(&[("endpoint", "http://stored.local/x".into())])).unwrap();
    assert_eq!(resolved.http["_"].endpoint.as_ref().unwrap().string(), "http://legacy.local/a");
}

#[test]
fn an_unparsable_legacy_endpoint_is_skipped_and_reported_once() {
    let _e = env_with(&[("S3LITE_AUDIT_LOGGER_HTTP_ENDPOINT", "ftp://nope")]);
    let config_for_sub_sys = logger::lookup_config_for_sub_sys(&ctx(), &config::Config::default(), config::AUDIT_WEBHOOK_SUB_SYS).unwrap();
    assert!(config_for_sub_sys.audit_webhook.is_empty());
}

#[test]
fn invalid_values_are_rejected_with_a_named_error() {
    let _e = clean();
    let sub = config::LOGGER_WEBHOOK_SUB_SYS;
    let bad = |k: &str, raw: &str| lookup(sub, &webhook(&[(k, raw.into())])).err().map(|error| error.to_string()).unwrap_or_default();
    assert_eq!(bad("queue_size", "0"), "invalid queue_size value");
    assert_eq!(bad("batch_size", "0"), "invalid batch_size value");
    assert!(bad("max_retry", "-1").contains("invalid -1 max_retry"));
    assert!(bad("retry_interval", "2m").contains("maximum allowed value for retry interval is '1m'"));
    assert!(bad("http_timeout", "500ms").contains("minimum value allowed for http_timeout is '1s'"));
    assert!(!bad("endpoint", "ftp://x").is_empty(), "only http and https endpoints");
    assert!(!bad("queue_size", "many").is_empty());
    assert!(!bad("client_cert", "/only/a/cert.pem").is_empty(), "a client certificate needs its key");
}

#[test]
fn an_unknown_key_is_rejected() {
    let _e = clean();
    let error = lookup(config::LOGGER_WEBHOOK_SUB_SYS, &webhook(&[("bogus", "1".into())])).err().unwrap();
    assert!(error.to_string().contains("bogus"), "{error}");
}

#[test]
fn the_audit_webhook_has_its_own_names_and_environment() {
    let _e = env_with(&[("S3LITE_AUDIT_WEBHOOK_QUEUE_SIZE", "50")]);
    let resolved = lookup(config::AUDIT_WEBHOOK_SUB_SYS, &webhook(&[])).unwrap();
    let audit_webhook = &resolved.audit_webhook["_"];
    assert_eq!(audit_webhook.name, "audit-_");
    assert_eq!(audit_webhook.queue_size, 50);
    assert!(resolved.http.is_empty());
}

#[test]
fn the_audit_kafka_target_collects_brokers_credentials_and_flags() {
    let _e = clean();
    let kv = [
        ("enable", "on"),
        ("brokers", "k1.local:9092,k2.local:9093"),
        ("topic", "audit"),
        ("sasl", "on"),
        ("sasl_username", "u"),
        ("sasl_password", "p"),
        ("sasl_mechanism", "sha256"),
        ("tls", "on"),
        ("tls_skip_verify", "on"),
        ("tls_client_auth", "2"),
        ("version", "2.8.0"),
        ("queue_size", "77"),
        ("queue_dir", "/tmp/q"),
    ];
    let config_for_sub_sys = logger::lookup_config_for_sub_sys(&ctx(), &scfg(config::AUDIT_KAFKA_SUB_SYS, config::DEFAULT, &kv), config::AUDIT_KAFKA_SUB_SYS).unwrap();
    let k = &config_for_sub_sys.audit_kafka["_"];
    assert!(k.enabled);
    assert_eq!(k.brokers.iter().map(s3lite_kernel::domain::kernel::net::Host::string).collect::<Vec<_>>(), ["k1.local:9092", "k2.local:9093"]);
    assert_eq!((k.topic.as_str(), k.version.as_str(), k.queue_size, k.queue_dir.as_str()), ("audit", "2.8.0", 77, "/tmp/q"));
    assert!(k.sasl.enable && k.tls.enable && k.tls.skip_verify);
    assert_eq!((k.sasl.user.as_str(), k.sasl.password.as_str(), k.sasl.mechanism.as_str()), ("u", "p", "sha256"));
}

#[test]
fn the_audit_kafka_target_validates_brokers_and_numbers() {
    let _e = clean();
    let run = |kv: &[(&str, &str)]| {
        logger::lookup_config_for_sub_sys(&ctx(), &scfg(config::AUDIT_KAFKA_SUB_SYS, config::DEFAULT, kv), config::AUDIT_KAFKA_SUB_SYS)
    };
    assert!(run(&[("enable", "on")]).err().unwrap().to_string().contains("kafka 'brokers' cannot be empty"));
    assert_eq!(run(&[("enable", "on"), ("brokers", "k:9092"), ("queue_size", "0")]).err().unwrap().to_string(), "invalid queue_size value");
    assert!(run(&[("enable", "on"), ("brokers", "k:9092"), ("tls_client_auth", "x")]).is_err());
    assert!(run(&[("enable", "on"), ("brokers", "bad host:xx")]).is_err());
    assert!(run(&[("enable", "off"), ("brokers", "k:9092")]).unwrap().audit_kafka.is_empty());
}

#[test]
fn validate_sub_sys_config_reports_the_lookup_error_and_ignores_unknown_sub_systems() {
    let _e = clean();
    let bad = scfg(config::LOGGER_WEBHOOK_SUB_SYS, config::DEFAULT, &[("enable", "on"), ("endpoint", "http://x/y"), ("queue_size", "0")]);
    assert!(logger::validate_sub_sys_config(&ctx(), &bad, config::LOGGER_WEBHOOK_SUB_SYS).is_err());
    let good = scfg(config::LOGGER_WEBHOOK_SUB_SYS, config::DEFAULT, &[("enable", "on"), ("endpoint", "http://x/y")]);
    logger::validate_sub_sys_config(&ctx(), &good, config::LOGGER_WEBHOOK_SUB_SYS).unwrap();
    logger::validate_sub_sys_config(&ctx(), &bad, "no_such_subsys").unwrap();
    assert!(logger::lookup_config_for_sub_sys(&ctx(), &bad, "no_such_subsys").unwrap().http.is_empty());
}

#[test]
fn numbers_and_durations_that_are_none_are_rejected_for_both_webhooks() {
    let _e = clean();
    for sub in [config::LOGGER_WEBHOOK_SUB_SYS, config::AUDIT_WEBHOOK_SUB_SYS] {
        for (key, raw) in [("batch_size", "many"), ("max_retry", "many"), ("retry_interval", "soon"), ("http_timeout", "soon"), ("queue_size", "many"), ("queue_size", "0")] {
            assert!(lookup(sub, &webhook(&[(key, raw.into())])).is_err(), "{sub} {key}={raw}");
        }
    }
}

#[test]
fn the_audit_kafka_target_rejects_an_enable_flag_and_a_queue_size_that_are_none() {
    let _e = clean();
    let run = |kv: &[(&str, &str)]| logger::lookup_config_for_sub_sys(&ctx(), &scfg(config::AUDIT_KAFKA_SUB_SYS, config::DEFAULT, kv), config::AUDIT_KAFKA_SUB_SYS);
    assert!(run(&[("enable", "perhaps"), ("brokers", "k:9092")]).is_err());
    assert!(run(&[("enable", "on"), ("brokers", "k:9092"), ("queue_size", "many")]).is_err());
}

#[test]
fn a_legacy_endpoint_variable_without_a_value_names_no_target() {
    let _e = env_with(&[("S3LITE_LOGGER_HTTP_ENDPOINT", ""), ("S3LITE_AUDIT_LOGGER_HTTP_ENDPOINT", "")]);
    let logger_config = logger::lookup_config_for_sub_sys(&ctx(), &config::Config::default(), config::LOGGER_WEBHOOK_SUB_SYS).unwrap();
    let audit_config = logger::lookup_config_for_sub_sys(&ctx(), &config::Config::default(), config::AUDIT_WEBHOOK_SUB_SYS).unwrap();
    assert!(logger_config.http.is_empty() && audit_config.audit_webhook.is_empty());
}
