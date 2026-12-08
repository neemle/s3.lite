//! AMQP: the session, channel and publisher traits of the target and their `lapin` implementation.

use anyhow::{Error, Result};

pub type AmqpChannel = lapin::Channel;
pub type AmqpConnection = lapin::Connection;

/// lapin is async; the reference code is blocking. Bridge with block_on.
pub fn amqp_block<F: std::future::Future>(f: F) -> F::Output {
    s3lite_rt::block_on(f)
}

pub trait AmqpSession {
    type Channel: AmqpSessionChannel;

    fn open_event_channel(&self) -> Result<Self::Channel>;
    fn close_connection(&self) -> Result<()>;
}

pub trait AmqpSessionChannel {
    fn enable_event_confirms(&self) -> Result<()>;
    fn close_event_channel(&self) -> Result<()>;
}

impl AmqpSession for AmqpConnection {
    type Channel = AmqpChannel;

    fn open_event_channel(&self) -> Result<Self::Channel> {
        amqp_block(self.create_channel()).map_err(Error::from)
    }

    fn close_connection(&self) -> Result<()> {
        amqp_block(self.close(200, "OK".into())).map_err(Error::from)
    }
}

impl AmqpSessionChannel for AmqpChannel {
    fn enable_event_confirms(&self) -> Result<()> {
        amqp_block(self.confirm_select(lapin::options::ConfirmSelectOptions::default())).map_err(Error::from)
    }

    fn close_event_channel(&self) -> Result<()> {
        amqp_block(self.close(200, "OK".into())).map_err(Error::from)
    }
}

/// One `basic_publish` call.
pub struct Publication<'a> {
    pub exchange: &'a str,
    pub routing_key: &'a str,
    pub options: lapin::options::BasicPublishOptions,
    pub payload: &'a [u8],
    pub properties: lapin::BasicProperties,
}

pub trait AmqpPublisher {
    type Confirmation;

    fn declare_event_exchange(
        &self,
        exchange: &str,
        kind: lapin::ExchangeKind,
        options: lapin::options::ExchangeDeclareOptions,
    ) -> Result<()>;
    fn publish_event(&self, publication: Publication<'_>) -> Result<Self::Confirmation>;
    fn await_confirmation(&self, confirmation: Self::Confirmation) -> Result<bool>;
}

impl AmqpPublisher for AmqpChannel {
    type Confirmation = lapin::PublisherConfirm;

    fn declare_event_exchange(
        &self,
        exchange: &str,
        kind: lapin::ExchangeKind,
        options: lapin::options::ExchangeDeclareOptions,
    ) -> Result<()> {
        amqp_block(self.exchange_declare(exchange.into(), kind, options, lapin::types::FieldTable::default()))
            .map_err(Error::from)
    }

    fn publish_event(&self, publication: Publication<'_>) -> Result<Self::Confirmation> {
        amqp_block(self.basic_publish(
            publication.exchange.into(),
            publication.routing_key.into(),
            publication.options,
            publication.payload,
            publication.properties,
        ))
        .map_err(Error::from)
    }

    fn await_confirmation(&self, confirmation: Self::Confirmation) -> Result<bool> {
        amqp_block(confirmation).map(|confirmed| confirmed.is_ack()).map_err(Error::from)
    }
}
