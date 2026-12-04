use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(feature = "mqtt")]
use std::sync::mpsc;
#[cfg(feature = "mqtt")]
use crate::internal::{event::target::mqtt::constants::RECONNECT_INTERVAL, store::StoreError};
#[cfg(feature = "mqtt")]
use crate::prelude::Result;
#[cfg(feature = "mqtt")]
use rumqttc::{ClientError, Event, Outgoing, Packet, QoS};

// mqtt.Client (the part used here)
#[cfg(feature = "mqtt")]
pub struct MQTTClient {
    pub client: rumqttc::Client,
    pub connected: Arc<AtomicBool>,
    pub(super) session: Arc<MqttSession>,
}

#[cfg(feature = "mqtt")]
impl MQTTClient {
    pub(super) fn new(client: rumqttc::Client, connected: Arc<AtomicBool>, durable: bool) -> Self {
        let session = Arc::new(MqttSession { connected: connected.clone(), durable, pending: Default::default() });
        Self { client, connected, session }
    }

    pub(super) fn publish(&self, topic: &str, qos: QoS, data: Vec<u8>) -> Result<()> {
        let enqueue = || self.client.try_publish(topic, qos, false, data);
        if !self.session.durable {
            return enqueue().map_err(|_| StoreError::NotConnected.into());
        }
        let delivery = self.session.submit(qos, enqueue)?;
        s3lite_rt::blocking(|| delivery.recv_timeout(RECONNECT_INTERVAL)).map_err(|_| StoreError::NotConnected.into())
    }

pub(crate) fn is_connection_open(&self) -> bool {
        self.connected.load(Ordering::SeqCst)
    }

// Queues the disconnect without waiting: a client whose broker is gone has a full request buffer, and waiting for room in it
    // would never end.
    pub fn disconnect(&self, _quiesce: u32) {
        self.session.disconnect(|| {});
        let _ = self.client.try_disconnect();
    }
}

#[cfg(feature = "mqtt")]
pub(super) struct MqttSession {
    pub(super) connected: Arc<AtomicBool>,
    pub(super) durable: bool,
    // The disk replay sends one entry at a time. Keep its place even if the caller times out.
    pending: parking_lot::Mutex<Option<PendingPublish>>,
}

#[cfg(feature = "mqtt")]
struct PendingPublish {
    qos: QoS,
    packet_id: Option<u16>,
    delivered: mpsc::Sender<()>,
}

#[cfg(feature = "mqtt")]
impl MqttSession {
    pub(super) fn submit(&self, qos: QoS, enqueue: impl FnOnce() -> std::result::Result<(), ClientError>) -> Result<mpsc::Receiver<()>> {
        self.submit_boxed(qos, Box::new(enqueue))
    }

    // One instance for every enqueue closure, so the admission rules are measured and tested as one function.
    fn submit_boxed(&self, qos: QoS, enqueue: Box<dyn FnOnce() -> std::result::Result<(), ClientError> + '_>) -> Result<mpsc::Receiver<()>> {
        let mut pending = self.pending.lock();
        if !self.connected.load(Ordering::SeqCst) || pending.is_some() {
            return Err(StoreError::NotConnected.into());
        }
        enqueue().map_err(|_| StoreError::NotConnected)?;
        let (delivered, delivery) = mpsc::channel();
        *pending = Some(PendingPublish { qos, packet_id: None, delivered });
        Ok(delivery)
    }

    pub(super) fn observe(&self, event: Event) {
        if let Event::Incoming(Packet::ConnAck(_)) = event {
            self.connected.store(true, Ordering::SeqCst);
            return;
        }

        let mut pending = self.pending.lock();
        let Some(publish) = pending.as_mut() else { return };
        let (packet_id, qos) = match event {
            Event::Outgoing(Outgoing::Publish(packet_id)) => {
                let _ = publish.packet_id.get_or_insert(packet_id);
                return;
            }
            Event::Incoming(Packet::PubAck(ack)) => (ack.pkid, QoS::AtLeastOnce),
            Event::Incoming(Packet::PubComp(ack)) => (ack.pkid, QoS::ExactlyOnce),
            _ => return,
        };
        if let Some(acknowledged) = pending.take_if(|publish| publish.packet_id == Some(packet_id) && publish.qos == qos) {
            let _ = acknowledged.delivered.send(());
        }
    }

    pub(super) fn disconnect(&self, discard_requests: impl FnOnce()) {
        let mut pending = self.pending.lock();
        self.connected.store(false, Ordering::SeqCst);
        discard_requests();
        *pending = None;
    }
}
