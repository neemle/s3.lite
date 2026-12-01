use crate::internal::event::target::format::log_message;
use crate::internal::event::target::outcome::{deliver_stored, log_unless_offline, not_connected_if_refused};
use crate::prelude::Result;
use std::sync::Arc;
use crate::internal::{event, logger, once, store};
use crate::internal::event::target::nsq::NSQArgs;
#[cfg(feature = "nsq")]
use super::nsq_transport::{MakeProducer, Producer, make_producer};

#[cfg(all(test, feature = "nsq"))]
#[path = "nsq_target_tests.rs"]
mod tests;

// NSQTarget - NSQ target.
#[cfg(feature = "nsq")]
pub struct NSQTarget {
    pub init_once: once::Init,

    pub id: event::TargetID,
    pub args: NSQArgs,
    producer: std::sync::Mutex<Option<Producer>>,
    make_producer: MakeProducer,
    pub store: Option<Arc<dyn store::Store<event::Event>>>,
    pub logger_once: logger::LogOnce,
    pub quit_ch: tokio_util::sync::CancellationToken,
}

#[cfg(feature = "nsq")]
impl NSQTarget {
    pub(super) fn new(id: &str, args: NSQArgs, logger_once: logger::LogOnce, store: Option<Arc<dyn store::Store<event::Event>>>) -> Self {
        Self {
            init_once: Default::default(),
            id: event::TargetID { id: id.to_string(), name: "nsq".to_string() },
            args,
            producer: std::sync::Mutex::new(None),
            make_producer: Arc::new(make_producer),
            store,
            logger_once,
            quit_ch: tokio_util::sync::CancellationToken::new(),
        }
    }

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
        let mut slot = self.producer.lock().unwrap();
        self.require_open()?;
        let producer = slot.get_or_insert_with(|| (self.make_producer)(&self.args.nsqd_address.string()));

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
        let slot = self.producer.lock().unwrap();
        self.require_open()?;
        let producer = slot.as_ref().ok_or(store::StoreError::NotConnected)?;
        let (_, data) = log_message(event_data)?;
        producer.publish(&self.args.topic, &data)
    }

// SendFromStore - reads an event from store and sends it to NSQ.
    pub fn send_from_store(&self, key: store::Key) -> Result<()> {
        self.init().and_then(|()| self.check_active()).and_then(|()| deliver_stored(self.store.as_deref().unwrap(), &key, &|event_data| self.send(event_data)))
    }

// Close - closes underneath connections to NSQD server.
    pub fn close(&self) -> Result<()> {
        let _ = self.quit_ch.cancel(); // close(target.quitCh)
        let producer = self.producer.lock().unwrap().take();
        if let Some(producer) = producer {
            // this blocks until complete:
            producer.stop();
        }
        Ok(())
    }

    pub fn init(&self) -> Result<()> {
        self.require_open()?;
        self.init_once.execute(|| self.init_nsq())
    }

    fn require_open(&self) -> Result<()> {
        if self.quit_ch.is_cancelled() {
            return Err(store::StoreError::NotConnected.into());
        }
        Ok(())
    }

    pub(crate) fn init_nsq(&self) -> Result<()> {
        let mut slot = self.producer.lock().unwrap();
        self.require_open()?;
        let producer = (self.make_producer)(&self.args.nsqd_address.string());
        if let Err(error) = producer.ping() {
            drop(slot);
            log_unless_offline(&self.logger_once, &self.id, &error);
            producer.stop();
            return Err(not_connected_if_refused(error));
        }
        *slot = Some(producer);
        drop(slot);
        self.check_active()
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
