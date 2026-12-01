//! PORT OF go-src/internal/logger/config.go (657 lines)

#![warn(unused_must_use)]

mod console;
mod constants;
mod config_webhook;
mod config_sub;
mod config;
mod webhook_env;
mod webhook_spec;

pub use console::Console;
pub(crate) use constants::{
    AUTH_TOKEN, BATCH_SIZE, CLIENT_CERT, CLIENT_KEY, ENDPOINT, HTTP_TIMEOUT, KAFKA_BROKERS,
    KAFKA_CLIENT_TLS_CERT, KAFKA_CLIENT_TLS_KEY, KAFKA_SASL,
    KAFKA_SASL_MECHANISM, KAFKA_SASL_PASSWORD, KAFKA_SASL_USERNAME, KAFKA_TLS,
    KAFKA_TLS_CLIENT_AUTH, KAFKA_TLS_SKIP_VERIFY, KAFKA_TOPIC, KAFKA_VERSION, MAX_RETRY, PROXY, QUEUE_DIR, QUEUE_SIZE, RETRY_INTERVAL,
};
pub use constants::{DEFAULT_AUDIT_KAFKA_KVS, DEFAULT_AUDIT_WEBHOOK_KVS, DEFAULT_LOGGER_WEBHOOK_KVS};
pub use config_webhook::new_config;
pub use config_sub::{lookup_config_for_sub_sys, validate_sub_sys_config};
pub use config::Config;

#[cfg(test)]
#[path = "config_tests.rs"]
mod tests;

