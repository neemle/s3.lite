//! Per-interface network counters (`NetDevLine`, the wire type of the node metrics) and the procfs reader.
use crate::prelude::*;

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
    pub fn add(&mut self, o: &NetDevLine) {
        self.rx_bytes += o.rx_bytes;
        self.rx_packets += o.rx_packets;
        self.rx_errors += o.rx_errors;
        self.rx_dropped += o.rx_dropped;
        self.rx_fifo += o.rx_fifo;
        self.rx_frame += o.rx_frame;
        self.rx_compressed += o.rx_compressed;
        self.rx_multicast += o.rx_multicast;
        self.tx_bytes += o.tx_bytes;
        self.tx_packets += o.tx_packets;
        self.tx_errors += o.tx_errors;
        self.tx_dropped += o.tx_dropped;
        self.tx_fifo += o.tx_fifo;
        self.tx_collisions += o.tx_collisions;
        self.tx_carrier += o.tx_carrier;
        self.tx_compressed += o.tx_compressed;
    }
}

impl From<procfs::net::DeviceStatus> for NetDevLine {
    fn from(d: procfs::net::DeviceStatus) -> Self {
        NetDevLine {
            name: d.name,
            rx_bytes: d.recv_bytes,
            rx_packets: d.recv_packets,
            rx_errors: d.recv_errs,
            rx_dropped: d.recv_drop,
            rx_fifo: d.recv_fifo,
            rx_frame: d.recv_frame,
            rx_compressed: d.recv_compressed,
            rx_multicast: d.recv_multicast,
            tx_bytes: d.sent_bytes,
            tx_packets: d.sent_packets,
            tx_errors: d.sent_errs,
            tx_dropped: d.sent_drop,
            tx_fifo: d.sent_fifo,
            tx_collisions: d.sent_colls,
            tx_carrier: d.sent_carrier,
            tx_compressed: d.sent_compressed,
        }
    }
}
