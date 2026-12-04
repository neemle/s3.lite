use anyhow::anyhow;
use crate::prelude::Result;
use s3lite_ctx::Ctx;
use crate::internal::event::target::format::log_message;
use crate::internal::event::target::outcome::existing_only;
use std::sync::Arc;
use crate::internal::{event, logger, once, store};
use crate::internal::event::target::kafka::kafka_conn::{offline_if_kafka_conn, parse_kafka_version, producer_config};
use crate::internal::event::target::kafka::KafkaArgs;
use super::producer::{ConnectProducer, Connection};

#[cfg(test)]
#[path = "kafka_target_tests.rs"]
mod tests;

pub struct KafkaTarget {
    pub init_once: once::Init,

    pub id: event::TargetID,
    pub args: KafkaArgs,
    pub(super) producer: std::sync::Mutex<Option<Connection>>,
    pub(super) connect: Box<ConnectProducer>,
    pub store: Option<Arc<dyn store::Store<event::Event>>>,
    pub batch: Option<Arc<store::Batch<event::Event>>>,
    pub logger_once: logger::LogOnce,
    pub quit_ch: tokio_util::sync::CancellationToken,
}

impl KafkaTarget {
pub fn id(&self) -> event::TargetID {
        self.id.clone()
    }

pub fn name(&self) -> String {
        self.id().string()
    }

pub fn store(&self) -> Option<&dyn store::Store<event::Event>> {
        self.store.as_deref().map(|store| store as &dyn store::Store<event::Event>)
    }

pub fn is_active(&self) -> Result<bool> {
        self.init().and_then(|()| self.check_active()).map(|()| true)
    }

pub fn check_active(&self) -> Result<()> {
        if self.producer.lock().unwrap().is_none() { Err(store::StoreError::NotConnected.into()) } else { Ok(()) }
    }

// Save - saves the events to the store if queuestore is configured, which will be replayed when the kafka connection
    // is active.
    pub fn save(&self, event_data: event::Event) -> Result<()> {
        if let Some(state) = &self.store {
            if let Some(batch) = &self.batch {
                return batch.add_entry(event_data);
            }
            return state.put(event_data).map(|_key| ());
        }
        self.init().and_then(|()| self.send(event_data).map_err(offline_if_kafka_conn))
    }

fn producer_or_offline(&self) -> Result<Connection> {
        match self.producer.lock().unwrap().clone() {
            Some(value) => Ok(value),
            None => Err(store::StoreError::NotConnected.into()),
        }
    }

// send - sends an event to the kafka.
    pub fn send(&self, event_data: event::Event) -> Result<()> {
        self.producer_or_offline().and_then(|producer| log_message(event_data).and_then(|(key, data)| {
            producer.deliver(&self.args.topic, key.as_bytes(), data)
        }))
    }

// sendMultiple sends multiple messages to the kafka.
    pub(crate) fn send_multiple(&self, events: Vec<event::Event>) -> Result<()> {
        let producer = self.producer_or_offline()?;
        publish_batch(events, |key, data| producer.deliver(&self.args.topic, key, data))
    }

// SendFromStore - reads an event from store and sends it to Kafka.
    pub fn send_from_store(&self, key: store::Key) -> Result<()> {
        self.init()?;
        replay_queue(
            self.store.as_deref().unwrap(),
            &key,
            |event| self.send(event),
            |events| self.send_multiple(events),
        )
    }

// Close - closes underneath kafka connection.
    pub fn close(&self) -> Result<()> {
        let _ = self.quit_ch.cancel(); // close(target.quitCh)

        let flushed = self.batch.as_ref().map_or(Ok(()), |batch| batch.close());
        self.producer.lock().unwrap().take();
        flushed.inspect_err(|error| {
            (self.logger_once)(&Ctx::background(), Some(error), &self.id().string(), &[]);
        })
    }

pub fn init(&self) -> Result<()> {
        self.init_once.execute(|| self.init_kafka())
    }

pub(crate) fn init_kafka(&self) -> Result<()> {
        let args = &self.args;
        let version = if args.version.is_empty() { Ok(()) } else { parse_kafka_version(&args.version) };
        version
            .inspect_err(|error| (self.logger_once)(&Ctx::background(), Some(error), &self.id().string(), &[]))
            .and_then(|()| {
                (self.connect)(&producer_config(args)).map_err(|failure| {
                    // a broker that cannot be reached is the normal "target offline" case and not logged
                    if failure.offline {
                        return store::StoreError::NotConnected.into();
                    }
                    let error = anyhow!("{}", failure.error);
                    (self.logger_once)(&Ctx::background(), Some(&error), &self.id().string(), &[]);
                    failure.error
                })
            })
            .and_then(|producer| {
                *self.producer.lock().unwrap() = Some(producer);
                self.check_active()
            })
    }
}

fn publish_batch(
    events: Vec<event::Event>,
    mut publish: impl FnMut(&[u8], Vec<u8>) -> Result<()>,
) -> Result<()> {
    publish_messages(events, &mut publish)
}

// One instance for every publisher, so the batch rules are measured and tested as one function.
fn publish_messages(events: Vec<event::Event>, publish: &mut dyn FnMut(&[u8], Vec<u8>) -> Result<()>) -> Result<()> {
    let messages = events.into_iter().map(log_message).collect::<Result<Vec<_>>>()?;
    messages.into_iter().try_for_each(|(key, data)| publish(key.as_bytes(), data))
}

fn replay_queue(
    queue: &dyn store::Store<event::Event>,
    key: &store::Key,
    send: impl FnOnce(event::Event) -> Result<()>,
    send_batch: impl FnOnce(Vec<event::Event>) -> Result<()>,
) -> Result<()> {
    replay_entry(queue, key, Box::new(send), Box::new(send_batch))
}

// One instance for every sender, so the replay rules are measured and tested as one function.
fn replay_entry(
    queue: &dyn store::Store<event::Event>,
    key: &store::Key,
    send: Box<dyn FnOnce(event::Event) -> Result<()> + '_>,
    send_batch: Box<dyn FnOnce(Vec<event::Event>) -> Result<()> + '_>,
) -> Result<()> {
    let delivery = if key.item_count == 1 {
        existing_only(queue.get_value(key))?.map(send)
    } else if key.item_count > 1 {
        existing_only(queue.get_multiple(key))?.map(send_batch)
    } else {
        Some(Ok(()))
    };
    if let Some(result) = delivery {
        result.map_err(offline_if_kafka_conn)?;
        queue.delete_key(key)?;
    }
    Ok(())
}

impl store::Target for KafkaTarget {
    fn name(&self) -> String {
        KafkaTarget::name(self)
    }
    fn send_from_store(&self, key: store::Key) -> Result<()> {
        KafkaTarget::send_from_store(self, key)
    }
}
