use super::go_systime;
use crate::metrics::sorted;
use crate::metrics::cpu_stats::*;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::info::{MemInfo, TimedAction};
use crate::metrics::cpu_stats::{AvgStat, TimesStat};
use crate::site_replication::ReplicateInfo;
use s3lite_kernel::internal::net::NetDevLine;
use std::time::SystemTime;
use crate::metrics::opt_merge::go_zero_time;

// RPCMetrics contains metrics for RPC operations.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RPCMetrics {
    #[serde(rename = "collectedAt", with = "go_systime")]
    pub collected_at: SystemTime,
    #[serde(rename = "connected", default)]
    pub connected: i32,
    #[serde(rename = "reconnectCount", default)]
    pub reconnect_count: i64,
    #[serde(rename = "disconnected", default)]
    pub disconnected: i32,
    #[serde(rename = "outgoingStreams", default)]
    pub outgoing_streams: i64,
    #[serde(rename = "incomingStreams", default)]
    pub incoming_streams: i64,
    #[serde(rename = "outgoingBytes", default)]
    pub outgoing_bytes: i64,
    #[serde(rename = "incomingBytes", default)]
    pub incoming_bytes: i64,
    #[serde(rename = "outgoingMessages", default)]
    pub outgoing_messages: i64,
    #[serde(rename = "incomingMessages", default)]
    pub incoming_messages: i64,
    #[serde(rename = "outQueue", default)]
    pub out_queue: i64,
    #[serde(rename = "lastPongTime", with = "go_systime")]
    pub last_pong_time: SystemTime,
    #[serde(rename = "lastPingMS", default)]
    pub last_ping_ms: f64,
    // Maximum across all merged entries.
    #[serde(rename = "maxPingDurMS", default)]
    pub max_ping_dur_ms: f64,
    #[serde(rename = "lastConnectTime", with = "go_systime")]
    pub last_connect_time: SystemTime,
    #[serde(rename = "byDestination", default, skip_serializing_if = "HashMap::is_empty", serialize_with = "sorted")]
    pub by_destination: HashMap<String, RPCMetrics>,
    #[serde(rename = "byCaller", default, skip_serializing_if = "HashMap::is_empty", serialize_with = "sorted")]
    pub by_caller: HashMap<String, RPCMetrics>,
}

impl Default for RPCMetrics {
    fn default() -> Self {
        RPCMetrics {
            collected_at: go_zero_time(),
            connected: 0,
            reconnect_count: 0,
            disconnected: 0,
            outgoing_streams: 0,
            incoming_streams: 0,
            outgoing_bytes: 0,
            incoming_bytes: 0,
            outgoing_messages: 0,
            incoming_messages: 0,
            out_queue: 0,
            last_pong_time: go_zero_time(),
            last_ping_ms: 0.0,
            max_ping_dur_ms: 0.0,
            last_connect_time: go_zero_time(),
            by_destination: HashMap::new(),
            by_caller: HashMap::new(),
        }
    }
}

impl RPCMetrics {
// Merge other into 'm'.
    pub fn merge(&mut self, other: &RPCMetrics) {
        if self.collected_at < other.collected_at {
            // Use latest timestamp
            self.collected_at = other.collected_at;
        }
        if self.last_connect_time < other.last_connect_time {
            self.last_connect_time = other.last_connect_time;
        }
        self.connected += other.connected;
        self.disconnected += other.disconnected;
        self.reconnect_count += other.reconnect_count;
        self.outgoing_streams += other.outgoing_streams;
        self.incoming_streams += other.incoming_streams;
        self.outgoing_bytes += other.outgoing_bytes;
        self.incoming_bytes += other.incoming_bytes;
        self.outgoing_messages += other.outgoing_messages;
        self.incoming_messages += other.incoming_messages;
        self.out_queue += other.out_queue;
        if self.last_pong_time < other.last_pong_time {
            self.last_pong_time = other.last_pong_time;
            self.last_ping_ms = other.last_ping_ms;
        }
        if self.max_ping_dur_ms < other.max_ping_dur_ms {
            self.max_ping_dur_ms = other.max_ping_dur_ms;
        }
        for (k, value) in &other.by_destination {
            self.by_destination.entry(k.clone()).or_default().merge(value);
        }
        for (k, value) in &other.by_caller {
            self.by_caller.entry(k.clone()).or_default().merge(value);
        }
    }
}
