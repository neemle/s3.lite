use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

// mqtt.Client (the part used here)
#[cfg(feature = "mqtt")]
pub struct MQTTClient {
    pub client: rumqttc::Client,
    pub connected: Arc<AtomicBool>,
}

#[cfg(feature = "mqtt")]
impl MQTTClient {
pub(crate) fn is_connection_open(&self) -> bool {
        self.connected.load(Ordering::SeqCst)
    }

// Queues the disconnect without waiting: a client whose broker is gone has a full request buffer, and waiting for room in it
    // would never end.
    pub fn disconnect(&self, _quiesce: u32) {
        let _ = self.client.try_disconnect();
    }
}
