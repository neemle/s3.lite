//! Per-interface network counters (`NetDevLine`, the wire type of the node metrics) and the procfs reader.
use serde::{Deserialize, Serialize};
use base64::Engine as _;

/// Per-interface network counters (mirrors the procfs net/dev columns). The serde names are the admin API wire format.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NetDevLine {
    #[serde(rename = "name", default)]
    pub name: String,
    #[serde(rename = "rx_bytes", default)]
    pub rx_bytes: u64,
    #[serde(rename = "rx_packets", default)]
    pub rx_packets: u64,
    #[serde(rename = "rx_errors", default)]
    pub rx_errors: u64,
    #[serde(rename = "rx_dropped", default)]
    pub rx_dropped: u64,
    #[serde(rename = "rx_fifo", default)]
    pub rx_fifo: u64,
    #[serde(rename = "rx_frame", default)]
    pub rx_frame: u64,
    #[serde(rename = "rx_compressed", default)]
    pub rx_compressed: u64,
    #[serde(rename = "rx_multicast", default)]
    pub rx_multicast: u64,
    #[serde(rename = "tx_bytes", default)]
    pub tx_bytes: u64,
    #[serde(rename = "tx_packets", default)]
    pub tx_packets: u64,
    #[serde(rename = "tx_errors", default)]
    pub tx_errors: u64,
    #[serde(rename = "tx_dropped", default)]
    pub tx_dropped: u64,
    #[serde(rename = "tx_fifo", default)]
    pub tx_fifo: u64,
    #[serde(rename = "tx_collisions", default)]
    pub tx_collisions: u64,
    #[serde(rename = "tx_carrier", default)]
    pub tx_carrier: u64,
    #[serde(rename = "tx_compressed", default)]
    pub tx_compressed: u64,
}

impl NetDevLine {
    /// Adds every counter of `o` into `self` (the name is kept as is).
    pub fn add(&mut self, other: &NetDevLine) {
        self.rx_bytes += other.rx_bytes;
        self.rx_packets += other.rx_packets;
        self.rx_errors += other.rx_errors;
        self.rx_dropped += other.rx_dropped;
        self.rx_fifo += other.rx_fifo;
        self.rx_frame += other.rx_frame;
        self.rx_compressed += other.rx_compressed;
        self.rx_multicast += other.rx_multicast;
        self.tx_bytes += other.tx_bytes;
        self.tx_packets += other.tx_packets;
        self.tx_errors += other.tx_errors;
        self.tx_dropped += other.tx_dropped;
        self.tx_fifo += other.tx_fifo;
        self.tx_collisions += other.tx_collisions;
        self.tx_carrier += other.tx_carrier;
        self.tx_compressed += other.tx_compressed;
    }
}

impl From<procfs::net::DeviceStatus> for NetDevLine {
    fn from(device: procfs::net::DeviceStatus) -> Self {
        NetDevLine {
            name: device.name,
            rx_bytes: device.recv_bytes,
            rx_packets: device.recv_packets,
            rx_errors: device.recv_errs,
            rx_dropped: device.recv_drop,
            rx_fifo: device.recv_fifo,
            rx_frame: device.recv_frame,
            rx_compressed: device.recv_compressed,
            rx_multicast: device.recv_multicast,
            tx_bytes: device.sent_bytes,
            tx_packets: device.sent_packets,
            tx_errors: device.sent_errs,
            tx_dropped: device.sent_drop,
            tx_fifo: device.sent_fifo,
            tx_collisions: device.sent_colls,
            tx_carrier: device.sent_carrier,
            tx_compressed: device.sent_compressed,
        }
    }
}
