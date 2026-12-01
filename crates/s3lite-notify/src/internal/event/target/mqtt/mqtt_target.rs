use crate::prelude::Result;
use std::sync::Arc;
use crate::internal::{event, logger, once, store};
use crate::internal::event::target::{deliver_stored, log_message};
use std::sync::atomic::AtomicBool;
use crate::internal::event::target::mqtt::MQTTArgs;
#[cfg(feature = "mqtt")]
use crate::internal::event::target::mqtt::MQTTClient;
#[cfg(feature = "mqtt")]
use crate::internal::event::target::mqtt::mqtt_functions::{mqtt_options, spawn_connection_driver, wait_connected};

#[cfg(all(test, feature = "mqtt"))]
#[path = "mqtt_target_tests.rs"]
mod tests;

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
        let client = self.client_or_offline()?;
        if client.is_connection_open() { Ok(()) } else { Err(store::StoreError::NotConnected.into()) }
    }

    fn client_or_offline(&self) -> Result<Arc<MQTTClient>> {
        let client = self.client.lock().unwrap();
        self.require_open()?;
        client.clone().ok_or_else(|| store::StoreError::NotConnected.into())
    }

// send - sends an event to the mqtt.
    pub fn send(&self, event_data: event::Event) -> Result<()> {
        let client = self.client_or_offline()?;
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

    pub fn close(&self) -> Result<()> {
        self.quit_ch.cancel();
        let client = self.client.lock().unwrap().take();
        if let Some(client) = client {
            client.disconnect(100);
        }
        Ok(())
    }

    pub fn init(&self) -> Result<()> {
        self.require_open()?;
        self.init_once.execute(|| self.init_mqtt())
    }

    fn require_open(&self) -> Result<()> {
        if self.quit_ch.is_cancelled() {
            return Err(store::StoreError::NotConnected.into());
        }
        Ok(())
    }

    pub(crate) fn init_mqtt(&self) -> Result<()> {
        mqtt_options(&self.args)
            .and_then(|options| {
                let mut slot = self.client.lock().unwrap();
                self.require_open()?;
                let (client, connection) = rumqttc::Client::new(options, 10);
                let connected = Arc::new(AtomicBool::new(false));
                spawn_connection_driver(connection, connected.clone());
                *slot = Some(Arc::new(MQTTClient { client, connected: connected.clone() }));
                drop(slot);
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
