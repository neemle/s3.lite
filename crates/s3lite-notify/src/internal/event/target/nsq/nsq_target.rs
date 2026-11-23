use crate::pkg::net as xnet;
use s3lite_logger::internal::store::Store;
use crate::internal::event::target::format::log_message;
use crate::internal::event::target::mqtt::STORE_PREFIX;
use crate::internal::event::target::outcome::{deliver_stored, log_unless_offline, not_connected_if_refused};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;
use crate::internal::{event, logger, once, store};
use std::io::{Read, Write};
use std::path::Path;
use crate::internal::event::target::nsq::nsq_args::NSQArgs;
#[cfg(feature = "nsq")]
use crate::internal::event::target::nsq::nsq_producer::NSQProducer;

// NSQTarget - NSQ target.
#[cfg(feature = "nsq")]
pub struct NSQTarget {
    pub init_once: once::Init,

    pub id: event::TargetID,
    pub args: NSQArgs,
    pub producer: std::sync::Mutex<Option<Arc<NSQProducer>>>,
    pub store: Option<Arc<dyn store::Store<event::Event>>>,
    pub logger_once: logger::LogOnce,
    pub quit_ch: tokio_util::sync::CancellationToken,
}

#[cfg(feature = "nsq")]
impl NSQTarget {
// ID - returns target ID.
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
        let mut pg = self.producer.lock().unwrap();
        let producer = pg.get_or_insert_with(|| Arc::new(NSQProducer::new(&self.args.nsqd_address.string()))).clone();
        drop(pg);

        // To treat "connection refused" errors as errNotConnected.
        producer.ping().map_err(not_connected_if_refused)
    }

// Save - saves the events to the store which will be replayed when the nsq connection is active.
    pub fn save(&self, event_data: event::Event) -> Result<()> {
        if let Some(state) = &self.store {
            return state.put(event_data).map(|_key| ());
        }
        self.init().and_then(|()| self.check_active()).and_then(|()| self.send(event_data))
    }

// send - sends an event to the NSQ.
    pub fn send(&self, event_data: event::Event) -> Result<()> {
        let producer = self.producer.lock().unwrap().clone().unwrap();
        log_message(event_data).and_then(|(_, data)| producer.publish(&self.args.topic, &data))
    }

// SendFromStore - reads an event from store and sends it to NSQ.
    pub fn send_from_store(&self, key: store::Key) -> Result<()> {
        self.init().and_then(|()| self.check_active()).and_then(|()| deliver_stored(self.store.as_deref().unwrap(), &key, &|event_data| self.send(event_data)))
    }

// Close - closes underneath connections to NSQD server.
    pub fn close(&self) -> Result<()> {
        let _ = self.quit_ch.cancel(); // close(target.quitCh)
        if let Some(producer) = self.producer.lock().unwrap().as_ref() {
            // this blocks until complete:
            producer.stop();
        }
        Ok(())
    }

pub fn init(&self) -> Result<()> {
        self.init_once.execute(|| self.init_nsq())
    }

pub(crate) fn init_nsq(&self) -> Result<()> {
        let producer = Arc::new(NSQProducer::new(&self.args.nsqd_address.string()));
        *self.producer.lock().unwrap() = Some(producer.clone());

        producer
            .ping()
            .inspect_err(|error| {
                // To treat "connection refused" errors as errNotConnected.
                log_unless_offline(&self.logger_once, &self.id, error);
                producer.stop();
            })
            .and_then(|()| self.check_active())
    }
}

#[cfg(feature = "nsq")]
impl store::Target for NSQTarget {
    fn name(&self) -> String {
        NSQTarget::name(self)
    }
    fn send_from_store(&self, key: store::Key) -> Result<()> {
        NSQTarget::send_from_store(self, key)
    }
}
