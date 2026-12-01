use super::NSQProducer;
use crate::prelude::Result;
use std::io::{Read, Write};
use std::sync::Arc;

pub(super) trait NsqClient: Send + Sync {
    fn ping(&self) -> Result<()>;
    fn publish(&self, topic: &str, body: &[u8]) -> Result<()>;
    fn stop(&self);
}

pub(super) type Producer = Arc<dyn NsqClient>;
pub(super) type MakeProducer = Arc<dyn Fn(&str) -> Producer + Send + Sync>;

pub(super) fn make_producer(address: &str) -> Producer {
    Arc::new(NSQProducer::new(address))
}

impl<S: Read + Write + Send> NsqClient for NSQProducer<S> {
    fn ping(&self) -> Result<()> {
        NSQProducer::ping(self)
    }

    fn publish(&self, topic: &str, body: &[u8]) -> Result<()> {
        NSQProducer::publish(self, topic, body)
    }

    fn stop(&self) {
        NSQProducer::stop(self);
    }
}
