use s3lite_logger::internal::store::Store;
use s3lite_ctx::Ctx;
use crate::internal::event::target::format::log_message;
use crate::internal::event::target::mqtt::STORE_PREFIX;
use crate::internal::event::target::outcome::{deliver_stored, is_offline_error, not_connected_if_refused};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use crate::internal::{event, logger, once, store};
use std::path::Path;
use std::str::FromStr;
#[cfg(feature = "amqp")]
use crate::internal::event::target::amqp::amqp_uri_2::{amqp_block, dial_amqp, is_amqp_closed_err};
#[cfg(feature = "amqp")]
use crate::internal::event::target::amqp::amqp_connection::AmqpConnection;
#[cfg(feature = "amqp")]
use crate::internal::event::target::amqp::amqp_channel::AmqpChannel;
use crate::internal::event::target::amqp::amqp_args::AMQPArgs;

// AMQPTarget - AMQP target
#[cfg(feature = "amqp")]
pub struct AMQPTarget {
    pub init_once: once::Init,

    pub id: event::TargetID,
    pub args: AMQPArgs,
    // conn + connMutex sync.Mutex
    pub conn: std::sync::Mutex<Option<AmqpConnection>>,
    pub store: Option<Arc<dyn store::Store<event::Event>>>,
    pub logger_once: logger::LogOnce,

    pub quit_ch: tokio_util::sync::CancellationToken,
}

#[cfg(feature = "amqp")]
impl AMQPTarget {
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
            let _ = amqp_block(ch.close(200, "OK".into()));
        })
    }

// TODO(port): Go returns `chan amqp091.Confirmation` as the second value; lapin returns confirmations
    // from basic_publish, so a bool ("confirms enabled") is returned instead.
    pub(crate) fn channel(&self) -> Result<(AmqpChannel, bool)> {
        let mut conn_guard = self.conn.lock().unwrap(); // connMutex.Lock(); defer Unlock()

        conn_guard
            .as_ref()
            .map_or(Ok(None), |connection| self.channel_on_open_conn(connection))
            .and_then(|opened| opened.map_or_else(|| self.channel_on_new_conn(&mut conn_guard), Ok))
    }

// A channel of a newly dialed connection, which is kept for the next channels.
    fn channel_on_new_conn(&self, slot: &mut Option<AmqpConnection>) -> Result<(AmqpChannel, bool)> {
        dial_amqp(&self.args.url)
            .map_err(not_connected_if_refused)
            .and_then(|connection| {
                amqp_block(connection.create_channel()).map_err(Error::from).map(|ch| {
                    *slot = Some(connection);
                    ch
                })
            })
            .and_then(|ch| self.with_publisher_confirms(ch))
    }

// A channel of the already open connection; None when that connection turned out to be closed
    // (it is closed for good then, and the caller dials a new one).
    fn channel_on_open_conn(&self, connection: &AmqpConnection) -> Result<Option<(AmqpChannel, bool)>> {
        match amqp_block(connection.create_channel()) {
            Ok(ch) => self.with_publisher_confirms(ch).map(Some),
            Err(err) => {
                let err: Error = err.into();
                if !is_amqp_closed_err(&err) {
                    return Err(err);
                }

                // close when we know this is a network error.
                let _ = amqp_block(connection.close(200, "OK".into()));
                Ok(None)
            }
        }
    }

// Switches the channel to publisher confirms when they are enabled.
    fn with_publisher_confirms(&self, ch: AmqpChannel) -> Result<(AmqpChannel, bool)> {
        if !self.args.publisher_confirms {
            return Ok((ch, false));
        }
        // confirms := ch.NotifyPublish(make(chan amqp091.Confirmation, 1))
        match amqp_block(ch.confirm_select(lapin::options::ConfirmSelectOptions::default())) {
            Ok(()) => Ok((ch, true)),
            Err(error) => {
                let _ = amqp_block(ch.close(200, "OK".into()));
                Err(error.into())
            }
        }
    }

// send - sends an event to the AMQP091.
    pub fn send(&self, event_data: event::Event, ch: &AmqpChannel, _confirms: bool) -> Result<()> {
        log_message(event_data.clone()).and_then(|(_, data)| {
            self.declare_exchange(ch)
                .and_then(|()| {
                    amqp_block(ch.basic_publish(
                        self.args.exchange.as_str().into(),
                        self.args.routing_key.as_str().into(),
                        lapin::options::BasicPublishOptions { mandatory: self.args.mandatory, immediate: self.args.immediate },
                        &data,
                        self.publish_properties(&event_data),
                    ))
                    .map_err(Error::from)
                })
                .and_then(|confirm| {
                    // check for publisher confirms only if its enabled
                    if !self.args.publisher_confirms {
                        return Ok(());
                    }
                    amqp_block(confirm).map_err(Error::from).and_then(|confirmed| {
                        // TODO(port): amqp091.Confirmation.DeliveryTag has no direct lapin equivalent
                        if confirmed.is_ack() { Ok(()) } else { Err(anyhow!("failed delivery of delivery tag: {}", 0)) }
                    })
                })
        })
    }

fn declare_exchange(&self, ch: &AmqpChannel) -> Result<()> {
        amqp_block(ch.exchange_declare(
            self.args.exchange.as_str().into(),
            lapin::ExchangeKind::Custom(self.args.exchange_type.clone()),
            lapin::options::ExchangeDeclareOptions {
                passive: false,
                durable: self.args.durable,
                auto_delete: self.args.auto_deleted,
                internal: self.args.internal,
                nowait: self.args.no_wait,
            },
            lapin::types::FieldTable::default(),
        ))
        .map_err(Error::from)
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
            return state.put(event_data).map(|_key| ());
        }
        self.init().and_then(|()| self.channel()).and_then(|(ch, confirms)| {
            let result = self.send(event_data, &ch, confirms);
            // defer ch.Close()
            let _ = amqp_block(ch.close(200, "OK".into()));
            result
        })
    }

// SendFromStore - reads an event from store and sends it to AMQP091.
    pub fn send_from_store(&self, key: store::Key) -> Result<()> {
        self.init().and_then(|()| self.channel()).and_then(|(ch, confirms)| {
            let result = deliver_stored(self.store.as_deref().unwrap(), &key, &|event_data| self.send(event_data, &ch, confirms));
            // defer ch.Close()
            let _ = amqp_block(ch.close(200, "OK".into()));
            result
        })
    }

// Close - does nothing and available for interface compatibility.
    pub fn close(&self) -> Result<()> {
        let _ = self.quit_ch.cancel(); // close(target.quitCh)
        if let Some(connection) = self.conn.lock().unwrap().as_ref() {
            return amqp_block(connection.close(200, "OK".into())).map_err(std::convert::Into::into);
        }
        Ok(())
    }

pub fn init(&self) -> Result<()> {
        self.init_once.execute(|| self.init_amqp())
    }

pub(crate) fn init_amqp(&self) -> Result<()> {
        dial_amqp(&self.args.url)
            .inspect_err(|error| {
                if is_offline_error(error) {
                    (self.logger_once)(&Ctx::background(), Some(error), &self.id().string(), &[]);
                }
            })
            .map(|connection| *self.conn.lock().unwrap() = Some(connection))
    }
}

#[cfg(feature = "amqp")]
impl store::Target for AMQPTarget {
    fn name(&self) -> String {
        AMQPTarget::name(self)
    }
    fn send_from_store(&self, key: store::Key) -> Result<()> {
        AMQPTarget::send_from_store(self, key)
    }
}
