//! PORT OF go-src/internal/logger/target/kafka/kafka.go (406 lines)

#![warn(unused_must_use)]

mod log_chan;
mod log_once_fn;
mod constants;
mod config_tls;
mod config_sasl;
mod config;
mod producer;
mod target;
mod target_init_send;
mod entry_value;

pub(crate) use log_chan::LogChan;
pub(crate) use log_once_fn::LogOnceFn;
pub(crate) use constants::STATUS_OFFLINE;
pub use config_tls::ConfigTLS;
pub use config_sasl::ConfigSASL;
pub use config::Config;
pub use target::Target;
#[cfg(test)]
pub(crate) use target_init_send::NAME as KAFKA_NAME;
pub use entry_value::new;

#[cfg(test)]
#[path = "cancel_tests.rs"]
mod cancel_tests;
#[cfg(test)]
#[path = "producer_tests.rs"]
mod producer_tests;

