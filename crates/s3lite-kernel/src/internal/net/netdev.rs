//! Per-interface network counters (`NetDevLine`, the wire type of the node metrics) and the procfs reader.
use super::*;
use crate::prelude::*;

/// Per-interface network counters (mirrors the procfs net/dev columns). The serde names are the admin API wire format.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NetDevLine {
    #[serde(rename = "name", default)]
    pub Name: String,
    #[serde(rename = "rx_bytes", default)]
    pub RxBytes: u64,
    #[serde(rename = "rx_packets", default)]
    pub RxPackets: u64,
    #[serde(rename = "rx_errors", default)]
    pub RxErrors: u64,
    #[serde(rename = "rx_dropped", default)]
    pub RxDropped: u64,
    #[serde(rename = "rx_fifo", default)]
    pub RxFIFO: u64,
    #[serde(rename = "rx_frame", default)]
    pub RxFrame: u64,
    #[serde(rename = "rx_compressed", default)]
    pub RxCompressed: u64,
    #[serde(rename = "rx_multicast", default)]
    pub RxMulticast: u64,
    #[serde(rename = "tx_bytes", default)]
    pub TxBytes: u64,
    #[serde(rename = "tx_packets", default)]
    pub TxPackets: u64,
    #[serde(rename = "tx_errors", default)]
    pub TxErrors: u64,
    #[serde(rename = "tx_dropped", default)]
    pub TxDropped: u64,
    #[serde(rename = "tx_fifo", default)]
    pub TxFIFO: u64,
    #[serde(rename = "tx_collisions", default)]
    pub TxCollisions: u64,
    #[serde(rename = "tx_carrier", default)]
    pub TxCarrier: u64,
    #[serde(rename = "tx_compressed", default)]
    pub TxCompressed: u64,
}

impl NetDevLine {
    /// Adds every counter of `o` into `self` (the name is kept as is).
    pub fn add(&mut self, o: &NetDevLine) {
        self.RxBytes += o.RxBytes;
        self.RxPackets += o.RxPackets;
        self.RxErrors += o.RxErrors;
        self.RxDropped += o.RxDropped;
        self.RxFIFO += o.RxFIFO;
        self.RxFrame += o.RxFrame;
        self.RxCompressed += o.RxCompressed;
        self.RxMulticast += o.RxMulticast;
        self.TxBytes += o.TxBytes;
        self.TxPackets += o.TxPackets;
        self.TxErrors += o.TxErrors;
        self.TxDropped += o.TxDropped;
        self.TxFIFO += o.TxFIFO;
        self.TxCollisions += o.TxCollisions;
        self.TxCarrier += o.TxCarrier;
        self.TxCompressed += o.TxCompressed;
    }
}

#[cfg(target_os = "linux")]
impl From<procfs::net::DeviceStatus> for NetDevLine {
    fn from(d: procfs::net::DeviceStatus) -> Self {
        NetDevLine {
            Name: d.name,
            RxBytes: d.recv_bytes,
            RxPackets: d.recv_packets,
            RxErrors: d.recv_errs,
            RxDropped: d.recv_drop,
            RxFIFO: d.recv_fifo,
            RxFrame: d.recv_frame,
            RxCompressed: d.recv_compressed,
            RxMulticast: d.recv_multicast,
            TxBytes: d.sent_bytes,
            TxPackets: d.sent_packets,
            TxErrors: d.sent_errs,
            TxDropped: d.sent_drop,
            TxFIFO: d.sent_fifo,
            TxCollisions: d.sent_colls,
            TxCarrier: d.sent_carrier,
            TxCompressed: d.sent_compressed,
        }
    }
}
