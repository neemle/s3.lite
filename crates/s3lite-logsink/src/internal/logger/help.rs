//! PORT OF go-src/internal/logger/help.go (274 lines)
#![warn(unused_must_use)]
use crate::internal::logger::config::{
    AUTH_TOKEN, BATCH_SIZE, CLIENT_CERT, CLIENT_KEY, ENDPOINT, HTTP_TIMEOUT, KAFKA_BROKERS,
    KAFKA_CLIENT_TLS_CERT, KAFKA_CLIENT_TLS_KEY, KAFKA_SASL, KAFKA_SASL_MECHANISM,
    KAFKA_SASL_PASSWORD, KAFKA_SASL_USERNAME, KAFKA_TLS, KAFKA_TLS_CLIENT_AUTH,
    KAFKA_TLS_SKIP_VERIFY, KAFKA_TOPIC, KAFKA_VERSION, MAX_RETRY, PROXY, QUEUE_DIR, QUEUE_SIZE,
    RETRY_INTERVAL,
};
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;

use std::sync::LazyLock;

use crate::internal::config;
use crate::internal::config::{HelpKV, HelpKVS};

// Optional / Sensitive / Secret flags of a config.HelpKV.
#[derive(Clone, Copy)]
struct Flags {
    optional: bool,
    sensitive: bool,
    secret: bool,
}

const REQUIRED: Flags = Flags { optional: false, sensitive: false, secret: false };
const REQUIRED_SENSITIVE: Flags = Flags { optional: false, sensitive: true, secret: false };
const OPTIONAL: Flags = Flags { optional: true, sensitive: false, secret: false };
const OPTIONAL_SENSITIVE: Flags = Flags { optional: true, sensitive: true, secret: false };
const OPTIONAL_SECRET: Flags = Flags { optional: true, sensitive: true, secret: true };

// config.HelpKV{Key, Description, Optional, Type, Sensitive, Secret} literal shorthand.
fn hkv(key: &str, description: &str, type_: &str, flags: Flags) -> HelpKV {
    HelpKV {
        key: key.to_string(),
        description: description.to_string(),
        optional: flags.optional,
        type_: type_.to_string(),
        sensitive: flags.sensitive,
        secret: flags.secret,
        ..Default::default()
    }
}

// Help template for logger http and audit
pub static HELP: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        hkv(ENDPOINT, r#"HTTP(s) endpoint e.g. "http://localhost:8080/minio/logs/server""#, "url", REQUIRED_SENSITIVE),
        hkv(AUTH_TOKEN, "opaque string or JWT authorization token", "string", OPTIONAL_SECRET),
        hkv(CLIENT_CERT, "mTLS certificate for webhook authentication", "string", OPTIONAL_SENSITIVE),
        hkv(CLIENT_KEY, "mTLS certificate key for webhook authentication", "string", OPTIONAL_SENSITIVE),
        hkv(BATCH_SIZE, "Number of events per HTTP send to webhook target", "number", OPTIONAL),
        hkv(QUEUE_SIZE, "configure channel queue size for webhook targets", "number", OPTIONAL),
        hkv(QUEUE_DIR, "staging dir for undelivered logger messages e.g. '/home/logger-events'", "string", OPTIONAL),
        hkv(PROXY, "proxy url endpoint e.g. http(s)://proxy", "string", OPTIONAL),
        hkv(MAX_RETRY, "maximum retry count before we start dropping logged event(s)", "number", OPTIONAL),
        hkv(RETRY_INTERVAL, "sleep between each retries, allowed maximum value is '1m' e.g. '10s'", "duration", OPTIONAL),
        hkv(HTTP_TIMEOUT, "defines the maximum duration for each http request", "duration", OPTIONAL),
        hkv(config::COMMENT, config::DEFAULT_COMMENT, "sentence", OPTIONAL),
    ])
});

pub static HELP_WEBHOOK: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        hkv(ENDPOINT, r#"HTTP(s) endpoint e.g. "http://localhost:8080/minio/logs/audit""#, "url", REQUIRED_SENSITIVE),
        hkv(AUTH_TOKEN, "opaque string or JWT authorization token", "string", OPTIONAL_SECRET),
        hkv(CLIENT_CERT, "mTLS certificate for webhook authentication", "string", OPTIONAL_SENSITIVE),
        hkv(CLIENT_KEY, "mTLS certificate key for webhook authentication", "string", OPTIONAL_SENSITIVE),
        hkv(BATCH_SIZE, "Number of events per HTTP send to webhook target", "number", OPTIONAL),
        hkv(QUEUE_SIZE, "configure channel queue size for webhook targets", "number", OPTIONAL),
        hkv(QUEUE_DIR, "staging dir for undelivered audit messages e.g. '/home/audit-events'", "string", OPTIONAL),
        hkv(MAX_RETRY, "maximum retry count before we start dropping audit event(s)", "number", OPTIONAL),
        hkv(RETRY_INTERVAL, "sleep between each retries, allowed maximum value is '1m' e.g. '10s'", "duration", OPTIONAL),
        hkv(HTTP_TIMEOUT, "defines the maximum duration for each http request", "duration", OPTIONAL),
        hkv(config::COMMENT, config::DEFAULT_COMMENT, "sentence", OPTIONAL),
    ])
});

pub static HELP_KAFKA: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        hkv(KAFKA_BROKERS, "comma separated list of Kafka broker addresses", "csv", REQUIRED),
        hkv(KAFKA_TOPIC, "Kafka topic used for bucket notifications", "string", OPTIONAL),
        hkv(KAFKA_SASL_USERNAME, "username for SASL/PLAIN or SASL/SCRAM authentication", "string", OPTIONAL_SENSITIVE),
        hkv(KAFKA_SASL_PASSWORD, "password for SASL/PLAIN or SASL/SCRAM authentication", "string", OPTIONAL_SECRET),
        hkv(KAFKA_SASL_MECHANISM, "sasl authentication mechanism, default 'plain'", "string", OPTIONAL),
        hkv(KAFKA_TLS_CLIENT_AUTH, "clientAuth determines the Kafka server's policy for TLS client auth", "string", OPTIONAL),
        hkv(KAFKA_SASL, "set to 'on' to enable SASL authentication", "on|off", OPTIONAL),
        hkv(KAFKA_TLS, "set to 'on' to enable TLS", "on|off", OPTIONAL),
        hkv(KAFKA_TLS_SKIP_VERIFY, r#"trust server TLS without verification, defaults to "on" (verify)"#, "on|off", OPTIONAL),
        hkv(KAFKA_CLIENT_TLS_CERT, "path to client certificate for mTLS auth", "path", OPTIONAL_SENSITIVE),
        hkv(KAFKA_CLIENT_TLS_KEY, "path to client key for mTLS auth", "path", OPTIONAL_SENSITIVE),
        hkv(KAFKA_VERSION, "specify the version of the Kafka cluster", "string", OPTIONAL),
        hkv(QUEUE_SIZE, "configure channel queue size for Kafka targets", "number", OPTIONAL),
        hkv(QUEUE_DIR, "staging dir for undelivered audit messages to Kafka e.g. '/home/audit-events'", "string", OPTIONAL),
        hkv(config::COMMENT, config::DEFAULT_COMMENT, "sentence", OPTIONAL),
    ])
});
