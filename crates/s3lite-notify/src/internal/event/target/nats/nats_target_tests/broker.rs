use super::super::super::nats_transport::{Ack, NatsConnection, NatsStream};
use async_nats::client::{FlushError, PublishError, PublishErrorKind};
use async_nats::connection::State;
use async_nats::jetstream::context::{PublishError as StreamError, PublishErrorKind as StreamErrorKind};
use async_nats::jetstream::publish::PublishAck;
use bytes::Bytes;
use futures::future::BoxFuture;
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
pub(super) struct Broker(pub(super) Arc<Mutex<BrokerState>>);

#[derive(Default)]
pub(super) struct BrokerState {
    pub(super) disconnected: bool,
    pub(super) deliveries: Vec<Delivery>,
    pub(super) plain_error: Option<PublishErrorKind>,
    pub(super) stream_error: Option<StreamErrorKind>,
    pub(super) ack_error: Option<StreamErrorKind>,
    pub(super) acks: usize,
    pub(super) flushes: usize,
}

pub(super) struct Delivery {
    pub(super) subject: String,
    pub(super) payload: Bytes,
    pub(super) jetstream: bool,
}

impl NatsConnection for Broker {
    fn state(&self) -> State {
        if self.0.lock().unwrap().disconnected {
            State::Disconnected
        } else {
            State::Connected
        }
    }

    fn jet_stream(&self) -> Arc<dyn NatsStream> {
        Arc::new(self.clone())
    }

    fn publish_event(&self, subject: String, payload: Bytes) -> Result<(), PublishError> {
        let mut broker = self.0.lock().unwrap();
        if let Some(kind) = broker.plain_error.take() {
            return Err(PublishError::new(kind));
        }
        broker.deliveries.push(Delivery {
            subject,
            payload,
            jetstream: false,
        });
        Ok(())
    }

    fn flush_pending(&self) -> BoxFuture<'_, Result<(), FlushError>> {
        Box::pin(async {
            self.0.lock().unwrap().flushes += 1;
            Ok(())
        })
    }
}

impl NatsStream for Broker {
    fn publish_event(&self, subject: String, payload: Bytes) -> Result<Ack, StreamError> {
        let mut broker = self.0.lock().unwrap();
        if let Some(kind) = broker.stream_error.take() {
            return Err(StreamError::new(kind));
        }
        broker.deliveries.push(Delivery {
            subject,
            payload,
            jetstream: true,
        });
        let state = self.0.clone();
        Ok(Box::pin(async move {
            let mut broker = state.lock().unwrap();
            broker.acks += 1;
            match broker.ack_error.take() {
                Some(kind) => Err(StreamError::new(kind)),
                None => Ok(PublishAck {
                    stream: "objects".into(),
                    sequence: 1,
                    ..PublishAck::default()
                }),
            }
        }))
    }
}
