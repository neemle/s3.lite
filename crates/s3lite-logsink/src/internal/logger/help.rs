//! PORT OF go-src/internal/logger/help.go (274 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::sync::LazyLock;

use crate::internal::config;
use crate::internal::config::{HelpKV, HelpKVS};

// config.HelpKV{Key, Description, Optional, Type, Sensitive, Secret} literal shorthand.
fn hkv(Key: &str, Description: &str, Optional: bool, Type: &str, Sensitive: bool, Secret: bool) -> HelpKV {
    HelpKV {
        Key: Key.to_string(),
        Description: Description.to_string(),
        Optional,
        Type: Type.to_string(),
        Sensitive,
        Secret,
        ..Default::default()
    }
}

// Help template for logger http and audit
pub static Help: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        hkv(Endpoint, r#"HTTP(s) endpoint e.g. "http://localhost:8080/minio/logs/server""#, false, "url", true, false),
        hkv(AuthToken, "opaque string or JWT authorization token", true, "string", true, true),
        hkv(ClientCert, "mTLS certificate for webhook authentication", true, "string", true, false),
        hkv(ClientKey, "mTLS certificate key for webhook authentication", true, "string", true, false),
        hkv(BatchSize, "Number of events per HTTP send to webhook target", true, "number", false, false),
        hkv(QueueSize, "configure channel queue size for webhook targets", true, "number", false, false),
        hkv(QueueDir, "staging dir for undelivered logger messages e.g. '/home/logger-events'", true, "string", false, false),
        hkv(Proxy, "proxy url endpoint e.g. http(s)://proxy", true, "string", false, false),
        hkv(MaxRetry, "maximum retry count before we start dropping logged event(s)", true, "number", false, false),
        hkv(RetryInterval, "sleep between each retries, allowed maximum value is '1m' e.g. '10s'", true, "duration", false, false),
        hkv(httpTimeout, "defines the maximum duration for each http request", true, "duration", false, false),
        hkv(config::Comment, config::DefaultComment, true, "sentence", false, false),
    ])
});

pub static HelpWebhook: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        hkv(Endpoint, r#"HTTP(s) endpoint e.g. "http://localhost:8080/minio/logs/audit""#, false, "url", true, false),
        hkv(AuthToken, "opaque string or JWT authorization token", true, "string", true, true),
        hkv(ClientCert, "mTLS certificate for webhook authentication", true, "string", true, false),
        hkv(ClientKey, "mTLS certificate key for webhook authentication", true, "string", true, false),
        hkv(BatchSize, "Number of events per HTTP send to webhook target", true, "number", false, false),
        hkv(QueueSize, "configure channel queue size for webhook targets", true, "number", false, false),
        hkv(QueueDir, "staging dir for undelivered audit messages e.g. '/home/audit-events'", true, "string", false, false),
        hkv(MaxRetry, "maximum retry count before we start dropping audit event(s)", true, "number", false, false),
        hkv(RetryInterval, "sleep between each retries, allowed maximum value is '1m' e.g. '10s'", true, "duration", false, false),
        hkv(httpTimeout, "defines the maximum duration for each http request", true, "duration", false, false),
        hkv(config::Comment, config::DefaultComment, true, "sentence", false, false),
    ])
});

pub static HelpKafka: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        hkv(KafkaBrokers, "comma separated list of Kafka broker addresses", false, "csv", false, false),
        hkv(KafkaTopic, "Kafka topic used for bucket notifications", true, "string", false, false),
        hkv(KafkaSASLUsername, "username for SASL/PLAIN or SASL/SCRAM authentication", true, "string", true, false),
        hkv(KafkaSASLPassword, "password for SASL/PLAIN or SASL/SCRAM authentication", true, "string", true, true),
        hkv(KafkaSASLMechanism, "sasl authentication mechanism, default 'plain'", true, "string", false, false),
        hkv(KafkaTLSClientAuth, "clientAuth determines the Kafka server's policy for TLS client auth", true, "string", false, false),
        hkv(KafkaSASL, "set to 'on' to enable SASL authentication", true, "on|off", false, false),
        hkv(KafkaTLS, "set to 'on' to enable TLS", true, "on|off", false, false),
        hkv(KafkaTLSSkipVerify, r#"trust server TLS without verification, defaults to "on" (verify)"#, true, "on|off", false, false),
        hkv(KafkaClientTLSCert, "path to client certificate for mTLS auth", true, "path", true, false),
        hkv(KafkaClientTLSKey, "path to client key for mTLS auth", true, "path", true, false),
        hkv(KafkaVersion, "specify the version of the Kafka cluster", true, "string", false, false),
        hkv(QueueSize, "configure channel queue size for Kafka targets", true, "number", false, false),
        hkv(QueueDir, "staging dir for undelivered audit messages to Kafka e.g. '/home/audit-events'", true, "string", false, false),
        hkv(config::Comment, config::DefaultComment, true, "sentence", false, false),
    ])
});
