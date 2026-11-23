//! An in-process Kafka broker for the producer tests (feature `kafka-broker`).
//!
//! It speaks the six requests a producer sends (ApiVersions, Metadata, SaslHandshake, SaslAuthenticate, Produce and nothing
//! else) at the lowest versions the `rskafka` client accepts, so every frame is plain and the whole protocol fits one file.
//! It records what it was asked to produce (topic, partition, key, value, compression codec) and the SASL mechanisms it saw.
//!
//! Not verified against a real broker: SCRAM exchanges (the fake refuses any mechanism but PLAIN), tagged-field versions of the
//! requests, and replication. The client library has its own tests for those.

mod constants;
mod broker_settings;
mod produced_message;
mod observed;
mod shared;
mod fake_kafka;
mod serve_sasl;
mod reader;
mod writer;

pub use broker_settings::BrokerSettings;
pub use produced_message::ProducedMessage;
pub use fake_kafka::FakeKafka;
pub use serve_sasl::tls_server_config;

use constants::{API_VERSIONS, METADATA, NO_ERROR, PRODUCE, SASL_AUTHENTICATE, SASL_AUTHENTICATION_FAILED, SASL_HANDSHAKE, UNSUPPORTED_SASL_MECHANISM};
use observed::{Observed};
use shared::{Shared};
use serve_sasl::{accept_loop};
use reader::{Reader};
use writer::{Writer};
