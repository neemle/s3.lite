use crate::prelude::{Error, Result};
use s3lite_kafka::{KafkaConfig, Producer};
use std::sync::Arc;

use super::kafka_conn::kafka_block;

pub(super) trait NotificationProducer: Send + Sync {
    fn deliver(&self, topic: &str, key: &[u8], data: Vec<u8>) -> Result<()>;
}

impl NotificationProducer for Producer {
    fn deliver(&self, topic: &str, key: &[u8], data: Vec<u8>) -> Result<()> {
        kafka_block(self.send(topic, key, data)).map_err(Error::from)
    }
}

pub(super) struct ConnectFailure {
    pub(super) error: Error,
    pub(super) offline: bool,
}

pub(super) type Connection = Arc<dyn NotificationProducer>;
pub(super) type ConnectProducer = dyn Fn(&KafkaConfig) -> std::result::Result<Connection, ConnectFailure> + Send + Sync;

pub(super) fn connect_producer(config: &KafkaConfig) -> std::result::Result<Connection, ConnectFailure> {
    kafka_block(Producer::connect(config))
        .map(|producer| Arc::new(producer) as Connection)
        .map_err(|error| ConnectFailure { offline: error.is_connection(), error: Error::from(error) })
}

#[cfg(all(test, feature = "kafka"))]
#[path = "producer_connect_tests.rs"]
mod connect_tests;

#[cfg(all(test, feature = "kafka"))]
#[path = "producer_broker_tests.rs"]
mod broker_tests;
