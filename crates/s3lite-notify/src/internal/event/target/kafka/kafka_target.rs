use crate::pkg::net as xnet;
use s3lite_kafka as sk;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use std::path::Path;
use s3lite_logger::internal::store::Store;
use s3lite_ctx::Ctx;
use crate::internal::event::target::format::log_message;
use crate::internal::event::target::mqtt::STORE_PREFIX;
use crate::internal::event::target::outcome::existing_only;
use std::sync::Arc;
use crate::internal::{event, logger, once, store};
use crate::internal::event::target::kafka::kafka_conn::{kafka_block, offline_if_kafka_conn, parse_kafka_version, producer_config};
use crate::internal::event::target::kafka::kafka_args::KafkaArgs;

pub struct KafkaTarget {
    pub init_once: once::Init,

    pub id: event::TargetID,
    pub args: KafkaArgs,
    pub producer: std::sync::Mutex<Option<Arc<sk::Producer>>>,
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
        self.init().and_then(|()| self.send(event_data))
    }

fn producer_or_offline(&self) -> Result<Arc<sk::Producer>> {
        match self.producer.lock().unwrap().clone() {
            Some(value) => Ok(value),
            None => Err(store::StoreError::NotConnected.into()),
        }
    }

// send - sends an event to the kafka.
    pub fn send(&self, event_data: event::Event) -> Result<()> {
        self.producer_or_offline().and_then(|producer| log_message(event_data).and_then(|(key, data)| kafka_block(producer.send(&self.args.topic, key.as_bytes(), data)).map(|_sent| ()).map_err(Error::from)))
    }

// sendMultiple sends multiple messages to the kafka.
    pub(crate) fn send_multiple(&self, events: Vec<event::Event>) -> Result<()> {
        self.producer_or_offline().and_then(|producer| {
            events.into_iter().map(log_message).collect::<Result<Vec<_>>>().and_then(|msgs| {
                msgs.into_iter().try_for_each(|(key, data)| kafka_block(producer.send(&self.args.topic, key.as_bytes(), data)).map(|_sent| ()).map_err(Error::from))
            })
        })
    }

// SendFromStore - reads an event from store and sends it to Kafka.
    pub fn send_from_store(&self, key: store::Key) -> Result<()> {
        self.init().and_then(|()| {
            let queue = self.store.as_deref().unwrap();
            // None: the entry does not exist any more; an entry of no items has nothing to send
            let sent: Result<Option<Result<()>>> = if key.item_count == 1 {
                existing_only(queue.get_value(&key)).map(|found| found.map(|event_data| self.send(event_data)))
            } else if key.item_count > 1 {
                existing_only(queue.get_multiple(&key)).map(|found| found.map(|events| self.send_multiple(events)))
            } else {
                Ok(Some(Ok(())))
            };
            sent.and_then(|outcome| outcome.map_or(Ok(()), |result| result.map_err(offline_if_kafka_conn).and_then(|()| queue.delete_key(&key))))
        })
    }

// Close - closes underneath kafka connection.
    pub fn close(&self) -> Result<()> {
        let _ = self.quit_ch.cancel(); // close(target.quitCh)

        if let Some(batch) = &self.batch {
            let _ = batch.close(); // Go's batch.Close() has no result
        }

        self.producer.lock().unwrap().take();
        Ok(())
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
                kafka_block(sk::Producer::connect(&producer_config(args))).map_err(|error| {
                    // a broker that cannot be reached is the normal "target offline" case and not logged
                    if !error.is_connection() {
                        let error = anyhow!("{error}");
                        (self.logger_once)(&Ctx::background(), Some(&error), &self.id().string(), &[]);
                    }
                    Error::from(error)
                })
            })
            .and_then(|producer| {
                *self.producer.lock().unwrap() = Some(Arc::new(producer));
                self.check_active()
            })
    }
}

impl store::Target for KafkaTarget {
    fn name(&self) -> String {
        KafkaTarget::name(self)
    }
    fn send_from_store(&self, key: store::Key) -> Result<()> {
        KafkaTarget::send_from_store(self, key)
    }
}
