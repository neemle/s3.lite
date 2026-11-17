//! The logger sub-system configuration: defaults, store + environment lookup, validation errors.
use crate::common::{clean, ctx, env_with, scfg};
use s3lite_config::internal::config;
use s3lite_logsink::internal::logger as logger;
use std::time::Duration;

fn pairs(kvs: &config::KVS) -> Vec<(String, String)> {
    kvs.0.iter().map(|kv| (kv.Key.clone(), kv.Value.clone())).collect()
}

fn webhook<'a>(extra: &[(&'a str, &str)]) -> Vec<(&'a str, String)> {
    let mut v: Vec<(&'a str, String)> = vec![("enable", "on".into()), ("endpoint", "http://logs.local:8080/ingest".into())];
    for (k, val) in extra {
        v.retain(|(kk, _)| kk != k);
        v.push((k, val.to_string()));
    }
    v
}

fn lookup(sub: &str, kv: &[(&str, String)]) -> anyhow::Result<logger::Config> {
    let owned: Vec<(&str, &str)> = kv.iter().map(|(k, v)| (*k, v.as_str())).collect();
    logger::LookupConfigForSubSys(&ctx(), &scfg(sub, config::Default, &owned), sub)
}

#[test]
fn the_default_key_value_sets_list_every_key_with_its_default() {
    let w = pairs(&logger::DefaultLoggerWebhookKVS);
    let keys: Vec<&str> = w.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(keys, ["enable", "endpoint", "auth_token", "client_cert", "client_key", "proxy", "batch_size", "queue_size", "queue_dir", "max_retry", "retry_interval", "http_timeout"]);
    let get = |k: &str| w.iter().find(|(kk, _)| kk == k).unwrap().1.clone();
    assert_eq!((get("enable").as_str(), get("batch_size").as_str(), get("queue_size").as_str()), ("off", "1", "100000"));
    assert_eq!((get("max_retry").as_str(), get("retry_interval").as_str(), get("http_timeout").as_str()), ("0", "3s", "5s"));
    let audit = pairs(&logger::DefaultAuditWebhookKVS);
    assert!(audit.iter().all(|(k, _)| k != "proxy"), "the audit webhook has no proxy key");
    assert_eq!(audit.len(), w.len() - 1);
    let kafka = pairs(&logger::DefaultAuditKafkaKVS);
    let kget = |k: &str| kafka.iter().find(|(kk, _)| kk == k).unwrap().1.clone();
    assert_eq!((kget("sasl_mechanism").as_str(), kget("tls_client_auth").as_str(), kget("queue_size").as_str()), ("plain", "0", "100000"));
}

#[test]
fn new_config_has_the_console_target_on_and_nothing_else() {
    let c = logger::NewConfig();
    assert!(c.Console.Enabled);
    assert!(c.HTTP.is_empty() && c.AuditWebhook.is_empty() && c.AuditKafka.is_empty());
}

#[test]
fn an_enabled_webhook_becomes_a_logger_target_with_the_defaults_filled_in() {
    let _e = clean();
    let c = lookup(config::LoggerWebhookSubSys, &webhook(&[("auth_token", "Bearer t".into())])).unwrap();
    let t = &c.HTTP["_"];
    assert!(t.Enabled);
    assert_eq!(t.Name, "logger-_");
    assert_eq!(t.Endpoint.as_ref().unwrap().String(), "http://logs.local:8080/ingest");
    assert_eq!(t.AuthToken, "Bearer t");
    assert_eq!((t.BatchSize, t.QueueSize, t.MaxRetry), (1, 100000, 0));
    assert_eq!((t.RetryIntvl, t.HTTPTimeout), (Duration::from_secs(3), Duration::from_secs(5)));
    assert!(c.AuditWebhook.is_empty() && c.AuditKafka.is_empty());
}

#[test]
fn a_disabled_or_unparsable_enable_value_skips_the_target() {
    let _e = clean();
    assert!(lookup(config::LoggerWebhookSubSys, &webhook(&[("enable", "off".into())])).unwrap().HTTP.is_empty());
    assert!(lookup(config::LoggerWebhookSubSys, &webhook(&[("enable", "maybe".into())])).unwrap().HTTP.is_empty());
}

#[test]
fn environment_variables_override_the_stored_values() {
    let _e = env_with(&[
        ("S3LITE_LOGGER_WEBHOOK_ENDPOINT", "http://env.local/in"),
        ("S3LITE_LOGGER_WEBHOOK_BATCH_SIZE", "10"),
        ("S3LITE_LOGGER_WEBHOOK_HTTP_TIMEOUT", "9s"),
    ]);
    let c = lookup(config::LoggerWebhookSubSys, &webhook(&[])).unwrap();
    let t = &c.HTTP["_"];
    assert_eq!(t.Endpoint.as_ref().unwrap().String(), "http://env.local/in");
    assert_eq!((t.BatchSize, t.HTTPTimeout), (10, Duration::from_secs(9)));
}

#[test]
fn a_target_that_only_exists_in_the_environment_is_found() {
    let _e = env_with(&[("S3LITE_LOGGER_WEBHOOK_ENABLE_T1", "on"), ("S3LITE_LOGGER_WEBHOOK_ENDPOINT_T1", "http://t1.local/x")]);
    let c = logger::LookupConfigForSubSys(&ctx(), &config::Config::default(), config::LoggerWebhookSubSys).unwrap();
    assert_eq!(c.HTTP.keys().collect::<Vec<_>>(), vec!["T1"]);
    assert_eq!(c.HTTP["T1"].Name, "logger-T1");
}

#[test]
fn the_legacy_endpoint_variables_enable_a_default_and_a_named_target() {
    let _e = env_with(&[("S3LITE_LOGGER_HTTP_ENDPOINT", "http://legacy.local/a"), ("S3LITE_LOGGER_HTTP_ENDPOINT_NAMED", "http://legacy.local/b")]);
    let c = logger::LookupConfigForSubSys(&ctx(), &config::Config::default(), config::LoggerWebhookSubSys).unwrap();
    assert_eq!(c.HTTP["_"].Endpoint.as_ref().unwrap().String(), "http://legacy.local/a");
    assert_eq!(c.HTTP["NAMED"].Endpoint.as_ref().unwrap().String(), "http://legacy.local/b");
    assert!(c.HTTP["_"].Enabled && c.HTTP["NAMED"].Enabled);
}

#[test]
fn a_legacy_target_wins_over_the_stored_one_of_the_same_name() {
    let _e = env_with(&[("S3LITE_LOGGER_HTTP_ENDPOINT", "http://legacy.local/a")]);
    let c = lookup(config::LoggerWebhookSubSys, &webhook(&[("endpoint", "http://stored.local/x".into())])).unwrap();
    assert_eq!(c.HTTP["_"].Endpoint.as_ref().unwrap().String(), "http://legacy.local/a");
}

#[test]
fn an_unparsable_legacy_endpoint_is_skipped_and_reported_once() {
    let _e = env_with(&[("S3LITE_AUDIT_LOGGER_HTTP_ENDPOINT", "ftp://nope")]);
    let c = logger::LookupConfigForSubSys(&ctx(), &config::Config::default(), config::AuditWebhookSubSys).unwrap();
    assert!(c.AuditWebhook.is_empty());
}

#[test]
fn invalid_values_are_rejected_with_a_named_error() {
    let _e = clean();
    let sub = config::LoggerWebhookSubSys;
    let bad = |k: &str, v: &str| lookup(sub, &webhook(&[(k, v.into())])).err().map(|e| e.to_string()).unwrap_or_default();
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
    let err = lookup(config::LoggerWebhookSubSys, &webhook(&[("bogus", "1".into())])).err().unwrap();
    assert!(err.to_string().contains("bogus"), "{err}");
}

#[test]
fn the_audit_webhook_has_its_own_names_and_environment() {
    let _e = env_with(&[("S3LITE_AUDIT_WEBHOOK_QUEUE_SIZE", "50")]);
    let c = lookup(config::AuditWebhookSubSys, &webhook(&[])).unwrap();
    let t = &c.AuditWebhook["_"];
    assert_eq!(t.Name, "audit-_");
    assert_eq!(t.QueueSize, 50);
    assert!(c.HTTP.is_empty());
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
    let c = logger::LookupConfigForSubSys(&ctx(), &scfg(config::AuditKafkaSubSys, config::Default, &kv), config::AuditKafkaSubSys).unwrap();
    let k = &c.AuditKafka["_"];
    assert!(k.Enabled);
    assert_eq!(k.Brokers.iter().map(s3lite_kernel::domain::kernel::net::Host::String).collect::<Vec<_>>(), ["k1.local:9092", "k2.local:9093"]);
    assert_eq!((k.Topic.as_str(), k.Version.as_str(), k.QueueSize, k.QueueDir.as_str()), ("audit", "2.8.0", 77, "/tmp/q"));
    assert!(k.SASL.Enable && k.TLS.Enable && k.TLS.SkipVerify);
    assert_eq!((k.SASL.User.as_str(), k.SASL.Password.as_str(), k.SASL.Mechanism.as_str()), ("u", "p", "sha256"));
}

#[test]
fn the_audit_kafka_target_validates_brokers_and_numbers() {
    let _e = clean();
    let run = |kv: &[(&str, &str)]| {
        logger::LookupConfigForSubSys(&ctx(), &scfg(config::AuditKafkaSubSys, config::Default, kv), config::AuditKafkaSubSys)
    };
    assert!(run(&[("enable", "on")]).err().unwrap().to_string().contains("kafka 'brokers' cannot be empty"));
    assert_eq!(run(&[("enable", "on"), ("brokers", "k:9092"), ("queue_size", "0")]).err().unwrap().to_string(), "invalid queue_size value");
    assert!(run(&[("enable", "on"), ("brokers", "k:9092"), ("tls_client_auth", "x")]).is_err());
    assert!(run(&[("enable", "on"), ("brokers", "bad host:xx")]).is_err());
    assert!(run(&[("enable", "off"), ("brokers", "k:9092")]).unwrap().AuditKafka.is_empty());
}

#[test]
fn validate_sub_sys_config_reports_the_lookup_error_and_ignores_unknown_sub_systems() {
    let _e = clean();
    let bad = scfg(config::LoggerWebhookSubSys, config::Default, &[("enable", "on"), ("endpoint", "http://x/y"), ("queue_size", "0")]);
    assert!(logger::ValidateSubSysConfig(&ctx(), &bad, config::LoggerWebhookSubSys).is_err());
    let good = scfg(config::LoggerWebhookSubSys, config::Default, &[("enable", "on"), ("endpoint", "http://x/y")]);
    logger::ValidateSubSysConfig(&ctx(), &good, config::LoggerWebhookSubSys).unwrap();
    logger::ValidateSubSysConfig(&ctx(), &bad, "no_such_subsys").unwrap();
    assert!(logger::LookupConfigForSubSys(&ctx(), &bad, "no_such_subsys").unwrap().HTTP.is_empty());
}
