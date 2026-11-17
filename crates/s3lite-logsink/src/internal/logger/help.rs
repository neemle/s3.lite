//! PORT OF go-src/internal/logger/help.go (274 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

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
fn hkv(Key: &str, Description: &str, Type: &str, flags: Flags) -> HelpKV {
    HelpKV {
        Key: Key.to_string(),
        Description: Description.to_string(),
        Optional: flags.optional,
        Type: Type.to_string(),
        Sensitive: flags.sensitive,
        Secret: flags.secret,
        ..Default::default()
    }
}

// Help template for logger http and audit
pub static Help: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        hkv(Endpoint, r#"HTTP(s) endpoint e.g. "http://localhost:8080/minio/logs/server""#, "url", REQUIRED_SENSITIVE),
        hkv(AuthToken, "opaque string or JWT authorization token", "string", OPTIONAL_SECRET),
        hkv(ClientCert, "mTLS certificate for webhook authentication", "string", OPTIONAL_SENSITIVE),
        hkv(ClientKey, "mTLS certificate key for webhook authentication", "string", OPTIONAL_SENSITIVE),
        hkv(BatchSize, "Number of events per HTTP send to webhook target", "number", OPTIONAL),
        hkv(QueueSize, "configure channel queue size for webhook targets", "number", OPTIONAL),
        hkv(QueueDir, "staging dir for undelivered logger messages e.g. '/home/logger-events'", "string", OPTIONAL),
        hkv(Proxy, "proxy url endpoint e.g. http(s)://proxy", "string", OPTIONAL),
        hkv(MaxRetry, "maximum retry count before we start dropping logged event(s)", "number", OPTIONAL),
        hkv(RetryInterval, "sleep between each retries, allowed maximum value is '1m' e.g. '10s'", "duration", OPTIONAL),
        hkv(httpTimeout, "defines the maximum duration for each http request", "duration", OPTIONAL),
        hkv(config::Comment, config::DefaultComment, "sentence", OPTIONAL),
    ])
});

pub static HelpWebhook: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        hkv(Endpoint, r#"HTTP(s) endpoint e.g. "http://localhost:8080/minio/logs/audit""#, "url", REQUIRED_SENSITIVE),
        hkv(AuthToken, "opaque string or JWT authorization token", "string", OPTIONAL_SECRET),
        hkv(ClientCert, "mTLS certificate for webhook authentication", "string", OPTIONAL_SENSITIVE),
        hkv(ClientKey, "mTLS certificate key for webhook authentication", "string", OPTIONAL_SENSITIVE),
        hkv(BatchSize, "Number of events per HTTP send to webhook target", "number", OPTIONAL),
        hkv(QueueSize, "configure channel queue size for webhook targets", "number", OPTIONAL),
        hkv(QueueDir, "staging dir for undelivered audit messages e.g. '/home/audit-events'", "string", OPTIONAL),
        hkv(MaxRetry, "maximum retry count before we start dropping audit event(s)", "number", OPTIONAL),
        hkv(RetryInterval, "sleep between each retries, allowed maximum value is '1m' e.g. '10s'", "duration", OPTIONAL),
        hkv(httpTimeout, "defines the maximum duration for each http request", "duration", OPTIONAL),
        hkv(config::Comment, config::DefaultComment, "sentence", OPTIONAL),
    ])
});

pub static HelpKafka: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        hkv(KafkaBrokers, "comma separated list of Kafka broker addresses", "csv", REQUIRED),
        hkv(KafkaTopic, "Kafka topic used for bucket notifications", "string", OPTIONAL),
        hkv(KafkaSASLUsername, "username for SASL/PLAIN or SASL/SCRAM authentication", "string", OPTIONAL_SENSITIVE),
        hkv(KafkaSASLPassword, "password for SASL/PLAIN or SASL/SCRAM authentication", "string", OPTIONAL_SECRET),
        hkv(KafkaSASLMechanism, "sasl authentication mechanism, default 'plain'", "string", OPTIONAL),
        hkv(KafkaTLSClientAuth, "clientAuth determines the Kafka server's policy for TLS client auth", "string", OPTIONAL),
        hkv(KafkaSASL, "set to 'on' to enable SASL authentication", "on|off", OPTIONAL),
        hkv(KafkaTLS, "set to 'on' to enable TLS", "on|off", OPTIONAL),
        hkv(KafkaTLSSkipVerify, r#"trust server TLS without verification, defaults to "on" (verify)"#, "on|off", OPTIONAL),
        hkv(KafkaClientTLSCert, "path to client certificate for mTLS auth", "path", OPTIONAL_SENSITIVE),
        hkv(KafkaClientTLSKey, "path to client key for mTLS auth", "path", OPTIONAL_SENSITIVE),
        hkv(KafkaVersion, "specify the version of the Kafka cluster", "string", OPTIONAL),
        hkv(QueueSize, "configure channel queue size for Kafka targets", "number", OPTIONAL),
        hkv(QueueDir, "staging dir for undelivered audit messages to Kafka e.g. '/home/audit-events'", "string", OPTIONAL),
        hkv(config::Comment, config::DefaultComment, "sentence", OPTIONAL),
    ])
});
