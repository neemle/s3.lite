//! The Kafka producer shared by the notification target (`s3lite-notify`) and the log / audit sink (`s3lite-logsink`).
//!
//! The protocol work (bootstrap, metadata, produce, TLS, SASL PLAIN and SCRAM-SHA-256/512, compression) is `rskafka`;
//! this crate adds what the two targets need on top of it: a keyed partitioner that picks the partition like sarama's
//! default hash partitioner (FNV-1a of the key), a cache of the per-partition clients, and the TLS client
//! configuration the `tls_*` settings describe.
//!
//! The producer is async; the callers (blocking target traits) bridge with their runtime.
mod config;
mod partitioner;
mod producer;
mod tls;

pub use config::{validate_version, Compression, KafkaConfig, SaslConfig, SaslMechanism, TlsSettings};
pub use producer::{Producer, MAX_RESPONSE_LEN};

/// Everything that can go wrong while connecting or producing.
#[derive(Debug, thiserror::Error)]
pub enum KafkaError {
    #[error("kafka: {0}")]
    Config(String),
    #[error("tls: {0}")]
    Tls(String),
    #[error("kafka: topic {0:?} has no partitions")]
    NoPartitions(String),
    #[error("{0}")]
    Client(#[from] rskafka::client::error::Error),
}

pub type Result<T> = std::result::Result<T, KafkaError>;

impl KafkaError {
    /// True when no broker could be reached (the bootstrap or a request failed at the connection level).
    pub fn is_connection(&self) -> bool {
        matches!(self, KafkaError::Client(rskafka::client::error::Error::Connection(_)))
    }
}



#[cfg(test)]
mod hostile_broker_tests;

#[cfg(test)]
mod producer_tests;
