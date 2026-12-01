use crate::internal::event::target::format::log_message;
use crate::internal::event::target::outcome::{deliver_stored, log_unless_offline, not_connected_if_refused};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use crate::internal::{event, logger, once, store};
#[cfg(feature = "amqp")]
use crate::internal::event::target::amqp::amqp_uri_dial::{amqp_block, is_amqp_closed_err};
#[cfg(feature = "amqp")]
use crate::internal::event::target::amqp::AmqpConnection;
#[cfg(feature = "amqp")]
use crate::internal::event::target::amqp::AmqpChannel;
use crate::internal::event::target::amqp::AMQPArgs;

#[cfg(all(test, feature = "amqp"))]
#[path = "amqp_target_tests.rs"]
mod tests;

#[cfg(all(test, feature = "amqp"))]
#[path = "amqp_session_tests.rs"]
mod session_tests;

#[cfg(all(test, feature = "amqp"))]
#[path = "amqp_bootstrap_tests.rs"]
mod bootstrap_tests;

// AMQPTarget - AMQP target
#[cfg(feature = "amqp")]
pub struct AMQPTarget<Session = AmqpConnection> {
    pub init_once: once::Init,

    pub id: event::TargetID,
    pub args: AMQPArgs,
    // conn + connMutex sync.Mutex
    pub conn: std::sync::Mutex<Option<Session>>,
    pub(super) dial: Box<dyn Fn(&str) -> Result<Session> + Send + Sync>,
    pub store: Option<Arc<dyn store::Store<event::Event>>>,
    pub logger_once: logger::LogOnce,

    pub quit_ch: tokio_util::sync::CancellationToken,
}

#[cfg(feature = "amqp")]
impl<Session: AmqpSession> AMQPTarget<Session>
where
    Session::Channel: AmqpPublisher,
{
// ID - returns TargetID.
    pub fn id(&self) -> event::TargetID {
        self.id.clone()
    }

// Name - returns the Name of the target.
    pub fn name(&self) -> String {
        self.id().string()
    }

// Store returns any underlying store if set.
    pub fn store(&self) -> Option<&dyn store::Store<event::Event>> {
        self.store.as_deref().map(|store| store as &dyn store::Store<event::Event>)
    }

// IsActive - Return true if target is up and active
    pub fn is_active(&self) -> Result<bool> {
        self.init().and_then(|()| self.check_active()).map(|()| true)
    }

pub fn check_active(&self) -> Result<()> {
        // defer ch.Close()
        self.channel().map(|(ch, _)| {
            let _ = ch.close_event_channel();
        })
    }

// TODO(port): Go returns `chan amqp091.Confirmation` as the second value; lapin returns confirmations
    // from basic_publish, so a bool ("confirms enabled") is returned instead.
    pub(crate) fn channel(&self) -> Result<(Session::Channel, bool)> {
        let mut conn_guard = self.conn.lock().unwrap(); // connMutex.Lock(); defer Unlock()
        self.require_open()?;
        self.channel_with(&mut conn_guard, &|| (self.dial)(&self.args.url))
    }

    fn channel_with<C: AmqpSession>(
        &self,
        slot: &mut Option<C>,
        dial: &dyn Fn() -> Result<C>,
    ) -> Result<(C::Channel, bool)> {
        if let Some(connection) = slot.as_ref() {
            match connection.open_event_channel() {
                Ok(channel) => return self.with_publisher_confirms(channel),
                Err(error) if !is_amqp_closed_err(&error) => return Err(error),
                Err(_) => {
                    let _ = connection.close_connection();
                }
            }
        }

        let connection = dial().map_err(not_connected_if_refused)?;
        let channel = connection.open_event_channel()?;
        *slot = Some(connection);
        self.with_publisher_confirms(channel)
    }

    fn with_publisher_confirms<C: AmqpSessionChannel>(&self, channel: C) -> Result<(C, bool)> {
        if !self.args.publisher_confirms {
            return Ok((channel, false));
        }
        if let Err(error) = channel.enable_event_confirms() {
            let _ = channel.close_event_channel();
            return Err(error);
        }
        Ok((channel, true))
    }

// send - sends an event to the AMQP091.
    pub fn send(&self, event_data: event::Event, ch: &Session::Channel, _confirms: bool) -> Result<()> {
        self.require_open()?;
        self.send_with(event_data, ch)
    }

    fn send_with<P: AmqpPublisher>(&self, event_data: event::Event, publisher: &P) -> Result<()> {
        let (_, payload) = log_message(event_data.clone())?;
        let exchange = &self.args.exchange;
        publisher.declare_event_exchange(
            exchange,
            lapin::ExchangeKind::Custom(self.args.exchange_type.clone()),
            lapin::options::ExchangeDeclareOptions {
                passive: false,
                durable: self.args.durable,
                auto_delete: self.args.auto_deleted,
                internal: self.args.internal,
                nowait: self.args.no_wait,
            },
        )?;
        let confirmation = publisher.publish_event(Publication {
            exchange,
            routing_key: &self.args.routing_key,
            options: lapin::options::BasicPublishOptions {
                mandatory: self.args.mandatory,
                immediate: self.args.immediate,
            },
            payload: &payload,
            properties: self.publish_properties(&event_data),
        })?;
        if self.args.publisher_confirms && !publisher.await_confirmation(confirmation)? {
            // lapin does not expose the delivery tag that amqp091 reports.
            return Err(anyhow!("failed delivery of delivery tag: {}", 0));
        }
        Ok(())
    }

fn publish_properties(&self, event_data: &event::Event) -> lapin::BasicProperties {
        let mut headers = lapin::types::FieldTable::default(); // amqp091.Table
        // Add more information here as required, but be aware to not overload headers
        headers.insert("minio-bucket".into(), lapin::types::AMQPValue::LongString(event_data.s3.bucket.name.clone().into()));
        headers.insert("minio-event".into(), lapin::types::AMQPValue::LongString(event_data.event_name.string().into()));
        lapin::BasicProperties::default()
            .with_headers(headers)
            .with_content_type("application/json".into())
            .with_delivery_mode(self.args.delivery_mode)
    }

// Save - saves the events to the store which will be replayed when the amqp connection is active.
    pub fn save(&self, event_data: event::Event) -> Result<()> {
        if let Some(state) = &self.store {
            let _connection = self.conn.lock().unwrap();
            self.require_open()?;
            return state.put(event_data).map(|_key| ());
        }
        self.init().and_then(|()| self.channel()).and_then(|(ch, confirms)| {
            let result = self.send(event_data, &ch, confirms);
            // defer ch.Close()
            let _ = ch.close_event_channel();
            result
        })
    }

// SendFromStore - reads an event from store and sends it to AMQP091.
    pub fn send_from_store(&self, key: store::Key) -> Result<()> {
        self.init().and_then(|()| self.channel()).and_then(|(ch, _)| {
            let result = self.send_stored_with(&key, &ch);
            // defer ch.Close()
            let _ = ch.close_event_channel();
            result
        })
    }

    fn send_stored_with<P: AmqpPublisher>(&self, key: &store::Key, publisher: &P) -> Result<()> {
        deliver_stored(self.store.as_deref().unwrap(), key, &|event_data| self.send_with(event_data, publisher))
    }

// Stops accepting notifications and releases the connection.
    pub fn close(&self) -> Result<()> {
        self.quit_ch.cancel();
        let connection = self.conn.lock().unwrap().take();
        if let Some(connection) = connection {
            return connection.close_connection();
        }
        Ok(())
    }

pub fn init(&self) -> Result<()> {
        self.require_open()?;
        self.init_once.execute(|| self.init_amqp())
    }

    fn require_open(&self) -> Result<()> {
        if self.quit_ch.is_cancelled() {
            return Err(store::StoreError::NotConnected.into());
        }
        Ok(())
    }

pub(crate) fn init_amqp(&self) -> Result<()> {
        let started = {
            let mut slot = self.conn.lock().unwrap();
            self.require_open()?;
            (self.dial)(&self.args.url).map(|connection| *slot = Some(connection))
        };
        started
            .inspect_err(|error| log_unless_offline(&self.logger_once, &self.id, error))
            .map_err(not_connected_if_refused)
    }
}

#[cfg(feature = "amqp")]
pub trait AmqpSession {
    type Channel: AmqpSessionChannel;

    fn open_event_channel(&self) -> Result<Self::Channel>;
    fn close_connection(&self) -> Result<()>;
}

#[cfg(feature = "amqp")]
pub trait AmqpSessionChannel {
    fn enable_event_confirms(&self) -> Result<()>;
    fn close_event_channel(&self) -> Result<()>;
}

#[cfg(feature = "amqp")]
impl AmqpSession for AmqpConnection {
    type Channel = AmqpChannel;

    fn open_event_channel(&self) -> Result<Self::Channel> {
        amqp_block(self.create_channel()).map_err(Error::from)
    }

    fn close_connection(&self) -> Result<()> {
        amqp_block(self.close(200, "OK".into())).map_err(Error::from)
    }
}

#[cfg(feature = "amqp")]
impl AmqpSessionChannel for AmqpChannel {
    fn enable_event_confirms(&self) -> Result<()> {
        amqp_block(self.confirm_select(lapin::options::ConfirmSelectOptions::default())).map_err(Error::from)
    }

    fn close_event_channel(&self) -> Result<()> {
        amqp_block(self.close(200, "OK".into())).map_err(Error::from)
    }
}

#[cfg(feature = "amqp")]
pub struct Publication<'a> {
    exchange: &'a str,
    routing_key: &'a str,
    options: lapin::options::BasicPublishOptions,
    payload: &'a [u8],
    properties: lapin::BasicProperties,
}

#[cfg(feature = "amqp")]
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

#[cfg(feature = "amqp")]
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

#[cfg(feature = "amqp")]
impl<Session: AmqpSession + Send> store::Target for AMQPTarget<Session>
where
    Session::Channel: AmqpPublisher,
{
    fn name(&self) -> String {
        AMQPTarget::name(self)
    }
    fn send_from_store(&self, key: store::Key) -> Result<()> {
        AMQPTarget::send_from_store(self, key)
    }
}
