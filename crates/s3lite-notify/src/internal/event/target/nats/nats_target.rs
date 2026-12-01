use crate::prelude::{Error, Result};
use std::sync::{Arc, Mutex};
use crate::internal::{event, logger, once, store};
use s3lite_ctx::Ctx;
use crate::internal::event::target::format::log_message;
use crate::internal::event::target::outcome::deliver_stored;
#[cfg(feature = "nats")]
use crate::internal::event::target::nats::nats_servers::{flush_for_close, nats_block, not_connected_if_no_servers, store_dialed};
#[cfg(feature = "nats")]
use super::nats_transport::{Connection, Dial, NatsStream, connect};
use crate::internal::event::target::nats::NATSArgs;

#[cfg(all(test, feature = "nats"))]
#[path = "nats_target_tests.rs"]
mod tests;

// NATSTarget - NATS target.
#[cfg(feature = "nats")]
pub struct NATSTarget {
    pub init_once: once::Init,

    pub id: event::TargetID,
    pub args: NATSArgs,
    dial: Dial,
    nats_conn: Mutex<Option<Connection>>,
    jstream: Mutex<Option<Arc<dyn NatsStream>>>,
    pub store: Option<Arc<dyn store::Store<event::Event>>>,
    pub logger_once: logger::LogOnce,
    pub quit_ch: tokio_util::sync::CancellationToken,
}

#[cfg(feature = "nats")]
impl NATSTarget {
    pub(super) fn new(
        id: &str,
        args: NATSArgs,
        logger_once: logger::LogOnce,
        store: Option<Arc<dyn store::Store<event::Event>>>,
    ) -> Self {
        Self {
            init_once: Default::default(),
            id: event::TargetID { id: id.to_string(), name: "nats".to_string() },
            args,
            dial: Arc::new(connect),
            nats_conn: Mutex::new(None),
            jstream: Mutex::new(None),
            store,
            logger_once,
            quit_ch: tokio_util::sync::CancellationToken::new(),
        }
    }

    fn dial(&self) -> Result<Connection> {
        let options = self.args.connect_options()?;
        (self.dial)(options, self.args.address.string()).map_err(Error::from)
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
        self.check_nats_conn().map_err(not_connected_if_no_servers).map(|connection| self.open_jet_stream(connection))
    }

// (Re)connects the NATS connection when it is gone and returns it. An existing connection that is not connected is an
    // offline target.
    fn check_nats_conn(&self) -> Result<Connection> {
        let mut nats_conn = self.nats_conn.lock().unwrap();
        match nats_conn.as_ref() {
            None => store_dialed(&mut nats_conn, self.dial()),
            Some(connection) if connection.state() == async_nats::connection::State::Connected => Ok(connection.clone()),
            Some(_) => Err(store::StoreError::NotConnected.into()),
        }
    }

// target.natsConn.JetStream(), when JetStream is enabled.
    fn open_jet_stream(&self, nats_conn: Connection) {
        if self.args.jet_stream.enable {
            *self.jstream.lock().unwrap() = Some(nats_conn.jet_stream());
        }
    }

// Save - saves the events to the store which will be replayed when the Nats connection is active.
    pub fn save(&self, event_data: event::Event) -> Result<()> {
        if let Some(state) = &self.store {
            return state.put(event_data).map(|_key| ());
        }
        self.init().and_then(|()| self.check_active()).and_then(|()| self.send(event_data))
    }

// send - sends an event to the Nats.
    pub fn send(&self, event_data: event::Event) -> Result<()> {
        let subject = self.args.subject.clone();
        log_message(event_data).and_then(|(_, data)| match self.jstream.lock().unwrap().clone() {
            Some(jstream) => {
                let ack = jstream.publish_event(subject, data.into())?;
                nats_block(ack).map(|_acknowledged| ()).map_err(Error::from)
            }
            None => {
                let nats_conn = self.nats_conn.lock().unwrap().clone().ok_or(store::StoreError::NotConnected)?;
                nats_conn.publish_event(subject, data.into()).map_err(Error::from)
            }
        })
    }

// SendFromStore - reads an event from store and sends it to Nats.
    pub fn send_from_store(&self, key: store::Key) -> Result<()> {
        self.init().and_then(|()| self.check_active()).and_then(|()| deliver_stored(self.store.as_deref().unwrap(), &key, &|event_data| self.send(event_data)))
    }

// Close - closes underneath connections to NATS server.
    pub fn close(&self) -> Result<()> {
        let _ = self.quit_ch.cancel(); // close(target.quitCh)
        if let Some(nats_conn) = self.nats_conn.lock().unwrap().as_ref() {
            flush_for_close(nats_conn); // natsConn.Close()
        }

        Ok(())
    }

pub fn init(&self) -> Result<()> {
        self.init_once.execute(|| self.init_nats())
    }

pub(crate) fn init_nats(&self) -> Result<()> {
        // the slot is locked for the dial only: the checks below lock it again
        let dialed = store_dialed(&mut self.nats_conn.lock().unwrap(), self.dial())
            .map_err(not_connected_if_no_servers);
        dialed
            .inspect_err(|error| {
                if error.downcast_ref() != Some(&store::StoreError::NotConnected) {
                    (self.logger_once)(&Ctx::background(), Some(error), &self.id().string(), &[]);
                }
            })
            .map(|connection| self.open_jet_stream(connection))
            .and_then(|()| self.check_active())
    }
}

#[cfg(feature = "nats")]
impl store::Target for NATSTarget {
    fn name(&self) -> String {
        NATSTarget::name(self)
    }
    fn send_from_store(&self, key: store::Key) -> Result<()> {
        NATSTarget::send_from_store(self, key)
    }
}
