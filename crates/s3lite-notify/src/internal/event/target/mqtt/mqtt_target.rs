use crate::pkg::net as xnet;
use s3lite_logger::internal::store::Store;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use crate::internal::{event, logger, once, store};
use crate::internal::event::target::{deliver_stored, log_message};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use crate::internal::event::target::mqtt::mqtt_args::MQTTArgs;
#[cfg(feature = "mqtt")]
use crate::internal::event::target::mqtt::mqtt_client::MQTTClient;
#[cfg(feature = "mqtt")]
use crate::internal::event::target::mqtt::mqtt_functions::{mqtt_options, spawn_connection_driver, wait_connected};

// MQTTTarget - MQTT target.
#[cfg(feature = "mqtt")]
pub struct MQTTTarget {
    pub init_once: once::Init,

    pub id: event::TargetID,
    pub args: MQTTArgs,
    pub client: std::sync::Mutex<Option<Arc<MQTTClient>>>,
    pub store: Option<Arc<dyn store::Store<event::Event>>>,
    pub quit_ch: tokio_util::sync::CancellationToken,
    pub logger_once: logger::LogOnce,
}

#[cfg(feature = "mqtt")]
impl MQTTTarget {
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
        let client = self.client.lock().unwrap().clone().unwrap();
        if client.is_connection_open() { Ok(()) } else { Err(store::StoreError::NotConnected.into()) }
    }

// send - sends an event to the mqtt.
    pub fn send(&self, event_data: event::Event) -> Result<()> {
        let client = self.client.lock().unwrap().clone().unwrap();
        let qos = match self.args.qo_s {
            0 => rumqttc::QoS::AtMostOnce,
            1 => rumqttc::QoS::AtLeastOnce,
            _ => rumqttc::QoS::ExactlyOnce,
        };
        // token := Publish(...); token.WaitTimeout(reconnectInterval)
        // TODO(port): rumqttc publish() blocks until queued, not until acked; no per-token wait.
        // A request that cannot be queued (the connection is down and its buffer is full, or it is closed) is an offline target.
        log_message(event_data).and_then(|(_, data)| client.client.try_publish(self.args.topic.clone(), qos, false, data).map_err(|_| store::StoreError::NotConnected.into()))
    }

// SendFromStore - reads an event from store and sends it to MQTT.
    pub fn send_from_store(&self, key: store::Key) -> Result<()> {
        // Do not send if the connection is not active.
        self.init().and_then(|()| self.check_active()).and_then(|()| deliver_stored(self.store.as_deref().unwrap(), &key, &|event_data| self.send(event_data)))
    }

// Save - saves the events to the store if queuestore is configured, which will
    // be replayed when the mqtt connection is active.
    pub fn save(&self, event_data: event::Event) -> Result<()> {
        if let Some(state) = &self.store {
            return state.put(event_data).map(|_key| ());
        }
        // Do not send if the connection is not active.
        self.init().and_then(|()| self.check_active()).and_then(|()| self.send(event_data))
    }

// Close - does nothing and available for interface compatibility.
    pub fn close(&self) -> Result<()> {
        if let Some(client) = self.client.lock().unwrap().as_ref() {
            client.disconnect(100);
        }
        let _ = self.quit_ch.cancel(); // close(target.quitCh)
        Ok(())
    }

pub fn init(&self) -> Result<()> {
        self.init_once.execute(|| self.init_mqtt())
    }

pub(crate) fn init_mqtt(&self) -> Result<()> {
        mqtt_options(&self.args)
            .and_then(|options| {
                let (client, connection) = rumqttc::Client::new(options, 10);
                let connected = Arc::new(AtomicBool::new(false));
                spawn_connection_driver(connection, connected.clone());
                *self.client.lock().unwrap() = Some(Arc::new(MQTTClient { client, connected: connected.clone() }));
                wait_connected(&connected)
            })
            .and_then(|()| self.check_active())
    }
}

#[cfg(feature = "mqtt")]
impl store::Target for MQTTTarget {
    fn name(&self) -> String {
        MQTTTarget::name(self)
    }
    fn send_from_store(&self, key: store::Key) -> Result<()> {
        MQTTTarget::send_from_store(self, key)
    }
}
