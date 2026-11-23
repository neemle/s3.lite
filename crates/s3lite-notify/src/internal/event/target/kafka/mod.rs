//! PORT OF go-src/internal/event/target/kafka.go (467 lines)

#![warn(unused_must_use)]

mod kafka_conn;
mod constants;
mod kafka_args;
mod kafka_args_tls;
mod kafka_args_sasl;
mod kafka_args_producer;
mod kafka_target;

pub use kafka_conn::{is_kafka_conn_err, new_kafka_target, parse_kafka_version};
pub(crate) use constants::{
    ENV_KAFKA_BATCH_COMMIT_TIMEOUT, ENV_KAFKA_BATCH_SIZE, ENV_KAFKA_BROKERS,
    ENV_KAFKA_CLIENT_TLS_CERT, ENV_KAFKA_CLIENT_TLS_KEY, ENV_KAFKA_ENABLE,
    ENV_KAFKA_PRODUCER_COMPRESSION_CODEC, ENV_KAFKA_PRODUCER_COMPRESSION_LEVEL,
    ENV_KAFKA_QUEUE_DIR, ENV_KAFKA_QUEUE_LIMIT, ENV_KAFKA_SASL_ENABLE, ENV_KAFKA_SASL_MECHANISM,
    ENV_KAFKA_SASL_PASSWORD, ENV_KAFKA_SASL_USERNAME, ENV_KAFKA_TLS, ENV_KAFKA_TLS_CLIENT_AUTH,
    ENV_KAFKA_TLS_SKIP_VERIFY, ENV_KAFKA_TOPIC, ENV_KAFKA_VERSION, KAFKA_BATCH_COMMIT_TIMEOUT,
    KAFKA_BATCH_SIZE, KAFKA_BROKERS, KAFKA_CLIENT_TLS_CERT, KAFKA_CLIENT_TLS_KEY,
    KAFKA_COMPRESSION_CODEC, KAFKA_COMPRESSION_LEVEL, KAFKA_QUEUE_DIR, KAFKA_QUEUE_LIMIT,
    KAFKA_SASL, KAFKA_SASL_MECHANISM, KAFKA_SASL_PASSWORD, KAFKA_SASL_USERNAME, KAFKA_TLS,
    KAFKA_TLS_CLIENT_AUTH, KAFKA_TLS_SKIP_VERIFY, KAFKA_TOPIC, KAFKA_VERSION,
};
pub use kafka_args::KafkaArgs;
pub use kafka_args_tls::KafkaArgsTLS;
pub use kafka_args_sasl::KafkaArgsSASL;
pub use kafka_args_producer::KafkaArgsProducer;
pub use kafka_target::KafkaTarget;

use kafka_conn::{kafka_block, offline_if_kafka_conn, producer_config};
