//! Help tables and the legacy-config migration helpers.
use s3lite_config::internal::config;
use s3lite_kernel::domain::kernel::net as xnet;
use s3lite_logsink::internal::logger::target::http;
use s3lite_logsink::internal::logger as logger;

fn keys(h: &config::HelpKVS) -> Vec<&str> {
    h.0.iter().map(|k| k.Key.as_str()).collect()
}

#[test]
fn the_logger_webhook_help_lists_the_keys_of_the_default_key_value_set() {
    let k = keys(&logger::Help);
    for kv in logger::DefaultLoggerWebhookKVS.0.iter().filter(|kv| kv.Key != "enable") {
        assert!(k.contains(&kv.Key.as_str()), "help for {} is missing", kv.Key);
    }
    assert_eq!(k.last().copied(), Some(config::Comment));
    let endpoint = &logger::Help.0[0];
    assert_eq!((endpoint.Key.as_str(), endpoint.Optional, endpoint.Type.as_str()), ("endpoint", false, "url"));
    assert!(endpoint.Description.contains("/minio/logs/server"));
}

#[test]
fn the_audit_webhook_help_has_no_proxy_and_flags_secrets() {
    let k = keys(&logger::HelpWebhook);
    assert!(!k.contains(&"proxy"));
    for kv in logger::DefaultAuditWebhookKVS.0.iter().filter(|kv| kv.Key != "enable") {
        assert!(k.contains(&kv.Key.as_str()), "help for {} is missing", kv.Key);
    }
    let token = logger::HelpWebhook.0.iter().find(|h| h.Key == "auth_token").unwrap();
    assert!(token.Sensitive && token.Secret);
    let cert = logger::HelpWebhook.0.iter().find(|h| h.Key == "client_cert").unwrap();
    assert!(cert.Sensitive && !cert.Secret);
}

#[test]
fn the_kafka_help_covers_every_default_key_and_marks_the_password_secret() {
    let k = keys(&logger::HelpKafka);
    for kv in logger::DefaultAuditKafkaKVS.0.iter().filter(|kv| kv.Key != "enable") {
        assert!(k.contains(&kv.Key.as_str()), "help for {} is missing", kv.Key);
    }
    let brokers = logger::HelpKafka.0.iter().find(|h| h.Key == "brokers").unwrap();
    assert!(!brokers.Optional && brokers.Type == "csv");
    let pw = logger::HelpKafka.0.iter().find(|h| h.Key == "sasl_password").unwrap();
    assert!(pw.Sensitive && pw.Secret);
}

fn enabled(url: &str, token: &str) -> http::Config {
    http::Config { Enabled: true, Endpoint: Some(xnet::ParseHTTPURL(url).unwrap()), AuthToken: token.into(), ..Default::default() }
}

fn kv_of(c: &config::Config, sub: &str, target: &str) -> Vec<(String, String)> {
    c[sub][target].0.iter().map(|kv| (kv.Key.clone(), kv.Value.clone())).collect()
}

#[test]
fn set_logger_http_migrates_an_enabled_target_to_key_value_form() {
    let mut c = config::Config::default();
    logger::SetLoggerHTTP(&mut c, "primary", enabled("http://h.local/x", "tok"));
    assert_eq!(
        kv_of(&c, config::LoggerWebhookSubSys, "primary"),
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
    logger::SetLoggerHTTPAudit(&mut c, "_", enabled("https://audit.local/in", ""));
    assert_eq!(kv_of(&c, config::AuditWebhookSubSys, "_")[1], ("endpoint".to_string(), "https://audit.local/in".to_string()));
    assert!(!c.contains_key(config::LoggerWebhookSubSys));
}

#[test]
fn disabled_targets_are_not_migrated() {
    let mut c = config::Config::default();
    logger::SetLoggerHTTP(&mut c, "a", http::Config::default());
    logger::SetLoggerHTTPAudit(&mut c, "a", http::Config::default());
    assert!(c.is_empty());
}
