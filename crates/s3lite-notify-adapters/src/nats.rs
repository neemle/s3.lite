//! NATS: the connection and JetStream traits of the target and their `async-nats` implementation.

use std::future::IntoFuture;
use std::sync::Arc;

use async_nats::client::{FlushError, PublishError};
use async_nats::connection::State;
use async_nats::jetstream::context::PublishError as StreamPublishError;
use async_nats::jetstream::publish::PublishAck;
use async_nats::{ConnectError, ConnectOptions};
use bytes::Bytes;
use futures::future::BoxFuture;

pub type Connection = Arc<dyn NatsConnection>;
pub type Dial = Arc<dyn Fn(ConnectOptions, String) -> Result<Connection, ConnectError> + Send + Sync>;
pub type Ack = BoxFuture<'static, Result<PublishAck, StreamPublishError>>;

pub trait NatsConnection: Send + Sync {
    fn state(&self) -> State;
    fn jet_stream(&self) -> Arc<dyn NatsStream>;
    fn publish_event(&self, subject: String, data: Bytes) -> Result<(), PublishError>;
    fn flush_pending(&self) -> BoxFuture<'_, Result<(), FlushError>>;
}

pub trait NatsStream: Send + Sync {
    fn publish_event(&self, subject: String, data: Bytes) -> Result<Ack, StreamPublishError>;
}

/// The reference blocking calls -> async async-nats; bridge with block_on.
pub fn nats_block<F: IntoFuture>(f: F) -> F::Output {
    s3lite_rt::block_on(f.into_future())
}

pub fn connect(options: ConnectOptions, address: String) -> Result<Connection, ConnectError> {
    nats_block(options.connect(address)).map(|client| Arc::new(client) as Connection)
}

impl NatsConnection for async_nats::Client {
    fn state(&self) -> State {
        self.connection_state()
    }

    fn jet_stream(&self) -> Arc<dyn NatsStream> {
        Arc::new(async_nats::jetstream::new(self.clone()))
    }

    fn publish_event(&self, subject: String, data: Bytes) -> Result<(), PublishError> {
        nats_block(self.publish(subject, data))
    }

    fn flush_pending(&self) -> BoxFuture<'_, Result<(), FlushError>> {
        Box::pin(self.flush())
    }
}

impl NatsStream for async_nats::jetstream::Context {
    fn publish_event(&self, subject: String, data: Bytes) -> Result<Ack, StreamPublishError> {
        nats_block(self.publish(subject, data)).map(IntoFuture::into_future)
    }
}
