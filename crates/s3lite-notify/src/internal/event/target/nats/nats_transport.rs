use std::future::IntoFuture;
use std::sync::Arc;

use async_nats::client::{FlushError, PublishError};
use async_nats::connection::State;
use async_nats::jetstream::context::PublishError as StreamPublishError;
use async_nats::jetstream::publish::PublishAck;
use async_nats::{ConnectError, ConnectOptions};
use bytes::Bytes;
use futures::future::BoxFuture;

use super::nats_servers::nats_block;
use super::{NatsConn, NatsJetStream};

pub(super) type Connection = Arc<dyn NatsConnection>;
pub(super) type Dial = Arc<dyn Fn(ConnectOptions, String) -> Result<Connection, ConnectError> + Send + Sync>;
pub(super) type Ack = BoxFuture<'static, Result<PublishAck, StreamPublishError>>;

pub(super) trait NatsConnection: Send + Sync {
    fn state(&self) -> State;
    fn jet_stream(&self) -> Arc<dyn NatsStream>;
    fn publish_event(&self, subject: String, data: Bytes) -> Result<(), PublishError>;
    fn flush_pending(&self) -> BoxFuture<'_, Result<(), FlushError>>;
}

pub(super) trait NatsStream: Send + Sync {
    fn publish_event(&self, subject: String, data: Bytes) -> Result<Ack, StreamPublishError>;
}

pub(super) fn connect(options: ConnectOptions, address: String) -> Result<Connection, ConnectError> {
    nats_block(options.connect(address)).map(|client| Arc::new(client) as Connection)
}

impl NatsConnection for NatsConn {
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

impl NatsStream for NatsJetStream {
    fn publish_event(&self, subject: String, data: Bytes) -> Result<Ack, StreamPublishError> {
        nats_block(self.publish(subject, data)).map(IntoFuture::into_future)
    }
}

#[cfg(all(test, feature = "nats"))]
#[path = "nats_dial_tests.rs"]
mod dial_tests;
