//! Help tables and the legacy-config migration helpers.
use s3lite_config::internal::config;
use s3lite_kernel::domain::kernel::net as xnet;
use s3lite_logsink::internal::logger::target::http;
use s3lite_logsink::internal::logger as logger;

fn keys(h: &config::HelpKVS) -> Vec<&str> {
    h.0.iter().map(|k| k.key.as_str()).collect()
}

#[test]
fn the_logger_webhook_help_lists_the_keys_of_the_default_key_value_set() {
    let k = keys(&logger::HELP);
    for kv in logger::DEFAULT_LOGGER_WEBHOOK_KVS.0.iter().filter(|kv| kv.key != "enable") {
        assert!(k.contains(&kv.key.as_str()), "help for {} is missing", kv.key);
    }
    assert_eq!(k.last().copied(), Some(config::COMMENT));
    let endpoint = &logger::HELP.0[0];
    assert_eq!((endpoint.key.as_str(), endpoint.optional, endpoint.type_.as_str()), ("endpoint", false, "url"));
    assert!(endpoint.description.contains("/minio/logs/server"));
}

#[test]
fn the_audit_webhook_help_has_no_proxy_and_flags_secrets() {
    let k = keys(&logger::HELP_WEBHOOK);
    assert!(!k.contains(&"proxy"));
    for kv in logger::DEFAULT_AUDIT_WEBHOOK_KVS.0.iter().filter(|kv| kv.key != "enable") {
        assert!(k.contains(&kv.key.as_str()), "help for {} is missing", kv.key);
    }
    let token = logger::HELP_WEBHOOK.0.iter().find(|h| h.key == "auth_token").unwrap();
    assert!(token.sensitive && token.secret);
    let cert = logger::HELP_WEBHOOK.0.iter().find(|h| h.key == "client_cert").unwrap();
    assert!(cert.sensitive && !cert.secret);
}

#[test]
fn the_kafka_help_covers_every_default_key_and_marks_the_password_secret() {
    let k = keys(&logger::HELP_KAFKA);
    for kv in logger::DEFAULT_AUDIT_KAFKA_KVS.0.iter().filter(|kv| kv.key != "enable") {
        assert!(k.contains(&kv.key.as_str()), "help for {} is missing", kv.key);
    }
    let brokers = logger::HELP_KAFKA.0.iter().find(|h| h.key == "brokers").unwrap();
    assert!(!brokers.optional && brokers.type_ == "csv");
    let pw = logger::HELP_KAFKA.0.iter().find(|h| h.key == "sasl_password").unwrap();
    assert!(pw.sensitive && pw.secret);
}

fn enabled(url: &str, token: &str) -> http::Config {
    http::Config { enabled: true, endpoint: Some(xnet::parse_httpurl(url).unwrap()), auth_token: token.into(), ..Default::default() }
}

fn kv_of(c: &config::Config, sub: &str, target: &str) -> Vec<(String, String)> {
    c[sub][target].0.iter().map(|kv| (kv.key.clone(), kv.value.clone())).collect()
}

#[test]
fn set_logger_http_migrates_an_enabled_target_to_key_value_form() {
    let mut c = config::Config::default();
    logger::set_logger_http(&mut c, "primary", enabled("http://h.local/x", "tok"));
    assert_eq!(
        kv_of(&c, config::LOGGER_WEBHOOK_SUB_SYS, "primary"),
        vec![
            ("enable".to_string(), "on".to_string()),
            ("endpoint".to_string(), "http://h.local/x".to_string()),
            ("auth_token".to_string(), "tok".to_string())
        ]
    );
}

#[test]
fn set_logger_http_audit_uses_the_audit_sub_system() {
    let mut c = config::Config::default();
    logger::set_logger_http_audit(&mut c, "_", enabled("https://audit.local/in", ""));
    assert_eq!(kv_of(&c, config::AUDIT_WEBHOOK_SUB_SYS, "_")[1], ("endpoint".to_string(), "https://audit.local/in".to_string()));
    assert!(!c.contains_key(config::LOGGER_WEBHOOK_SUB_SYS));
}

#[test]
fn disabled_targets_are_not_migrated() {
    let mut c = config::Config::default();
    logger::set_logger_http(&mut c, "a", http::Config::default());
    logger::set_logger_http_audit(&mut c, "a", http::Config::default());
    assert!(c.is_empty());
}
