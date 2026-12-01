use crate::prelude::Result;
use s3lite_kafka::{KafkaConfig, Producer};
use std::sync::Arc;

#[async_trait::async_trait]
pub(super) trait AuditProducer: Send + Sync {
    async fn send_unkeyed(&self, topic: &str, payload: Vec<u8>) -> s3lite_kafka::Result<()>;
}

#[async_trait::async_trait]
impl AuditProducer for Producer {
    async fn send_unkeyed(&self, topic: &str, payload: Vec<u8>) -> s3lite_kafka::Result<()> {
        Producer::send_unkeyed(self, topic, payload).await
    }
}

pub(super) type ConnectProducer = dyn Fn(&KafkaConfig) -> Result<Arc<dyn AuditProducer>> + Send + Sync;

pub(super) fn connect_producer(config: &KafkaConfig) -> Result<Arc<dyn AuditProducer>> {
    Ok(Arc::new(s3lite_rt::block_on(Producer::connect(config))?))
}
