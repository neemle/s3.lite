use crate::pkg::net as xnet;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use crate::internal::{event, logger, once, store};
use std::path::Path;
use s3lite_logger::internal::store::Store;
use s3lite_ctx::Ctx;
use crate::internal::event::target::format::log_message;
use crate::internal::event::target::mqtt::STORE_PREFIX;
use crate::internal::event::target::outcome::deliver_stored;
use std::time::Duration;
#[cfg(feature = "nats")]
use crate::internal::event::target::nats::nats_servers::{flush_for_close, nats_block, not_connected_if_no_servers, store_dialed};
use crate::internal::event::target::nats::nats_servers::is_nats_err_no_servers;
#[cfg(feature = "nats")]
use crate::internal::event::target::nats::nats_conn::NatsConn;
#[cfg(feature = "nats")]
use crate::internal::event::target::nats::nats_jet_stream::NatsJetStream;
use crate::internal::event::target::nats::nats_args::NATSArgs;

// NATSTarget - NATS target.
#[cfg(feature = "nats")]
pub struct NATSTarget {
    pub init_once: once::Init,

    pub id: event::TargetID,
    pub args: NATSArgs,
    pub nats_conn: std::sync::Mutex<Option<NatsConn>>,
    pub jstream: std::sync::Mutex<Option<NatsJetStream>>,
    pub store: Option<Arc<dyn store::Store<event::Event>>>,
    pub logger_once: logger::LogOnce,
    pub quit_ch: tokio_util::sync::CancellationToken,
}

#[cfg(feature = "nats")]
impl NATSTarget {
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
    fn check_nats_conn(&self) -> Result<NatsConn> {
        let mut nats_conn = self.nats_conn.lock().unwrap();
        match nats_conn.as_ref() {
            None => store_dialed(&mut nats_conn, self.args.connect_nats()),
            Some(connection) if connection.connection_state() == async_nats::connection::State::Connected => Ok(connection.clone()),
            Some(_) => Err(store::StoreError::NotConnected.into()),
        }
    }

// target.natsConn.JetStream(), when JetStream is enabled.
    fn open_jet_stream(&self, nats_conn: NatsConn) {
        if self.args.jet_stream.enable {
            *self.jstream.lock().unwrap() = Some(async_nats::jetstream::new(nats_conn));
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
                // _, err = target.jstream.Publish(subject, data)
                nats_block(jstream.publish(subject, data.into())).map_err(Error::from).and_then(|ack| nats_block(ack).map(|_acknowledged| ()).map_err(Error::from))
            }
            None => {
                let nats_conn = self.nats_conn.lock().unwrap().clone().unwrap();
                nats_block(nats_conn.publish(subject, data.into())).map_err(Error::from)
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
        let dialed = store_dialed(&mut self.nats_conn.lock().unwrap(), self.args.connect_nats());
        dialed
            .inspect_err(|error| {
                if !is_nats_err_no_servers(error) {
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
