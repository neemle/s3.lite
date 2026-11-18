//! PORT OF go-src/cmd/bucket-stats_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![warn(unused_must_use)] #![allow(unused_assignments)]
use super::*;

impl ReplQNodeStats {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 7);
        o = msgp::append_string(o, "NodeName");
        o = msgp::append_string(o, &z.node_name);
        o = msgp::append_string(o, "Uptime");
        o = msgp::append_int64(o, (*(&z.uptime)) as i64);
        o = msgp::append_string(o, "ActiveWorkers");
        o = msgp::wrap(z.active_workers.marshal_msg(o), &[])?;
        o = msgp::append_string(o, "XferStats");
        o = msgp::append_map_header(o, z.xfer_stats.len() as u32);
        for (zv1, zv2) in z.xfer_stats.iter() {
            o = msgp::append_string(o, zv1);
            o = msgp::wrap(zv2.marshal_msg(o), &[])?;
        }
        o = msgp::append_string(o, "TgtXferStats");
        o = msgp::append_map_header(o, z.tgt_xfer_stats.len() as u32);
        for (zv3, zv4) in z.tgt_xfer_stats.iter() {
            o = msgp::append_string(o, zv3);
            o = msgp::append_map_header(o, zv4.len() as u32);
            for (zv5, zv6) in zv4.iter() {
                o = msgp::append_string(o, zv5);
                o = msgp::wrap(zv6.marshal_msg(o), &[])?;
            }
        }
        o = msgp::append_string(o, "QStats");
        o = msgp::wrap(z.q_stats.marshal_msg(o), &[])?;
        o = msgp::append_string(o, "MRFStats");
        o = msgp::wrap(z.mrf_stats.marshal_msg(o), &[])?;
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "NodeName" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["NodeName"])?;
                    z.node_name = v.into();
                    bytes = r;
                }
                "Uptime" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["Uptime"])?;
                    z.uptime = v as _;
                    bytes = r;
                }
                "ActiveWorkers" => {
                    bytes = msgp::wrap(z.active_workers.unmarshal_msg(bytes), &["ActiveWorkers"])?;
                }
                "XferStats" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_map_header_bytes(bytes), &["XferStats"])?;
                        bytes = r;
                        let mut zv9 = std::mem::take(&mut z.xfer_stats);
                        zv9.clear();
                        for _ in 0..n {
                            let mut zv7 = msgp::KeyDefault::key_default(&zv9);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["XferStats"])?;
                            zv7 = v.into();
                            bytes = r;
                            let mut zv8 = msgp::ValDefault::val_default(&zv9);
                            bytes = msgp::wrap(zv8.unmarshal_msg(bytes), &["XferStats"])?;
                            zv9.insert(zv7, zv8);
                        }
                        z.xfer_stats = zv9;
                    }
                }
                "TgtXferStats" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_map_header_bytes(bytes), &["TgtXferStats"])?;
                        bytes = r;
                        let mut zv12 = std::mem::take(&mut z.tgt_xfer_stats);
                        zv12.clear();
                        for _ in 0..n {
                            let mut zv10 = msgp::KeyDefault::key_default(&zv12);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["TgtXferStats"])?;
                            zv10 = v.into();
                            bytes = r;
                            let mut zv11 = msgp::ValDefault::val_default(&zv12);
                            {
                                let (n, r) = msgp::wrap(msgp::read_map_header_bytes(bytes), &["TgtXferStats"])?;
                                bytes = r;
                                let mut zv15 = std::mem::take(&mut zv11);
                                zv15.clear();
                                for _ in 0..n {
                                    let mut zv13 = msgp::KeyDefault::key_default(&zv15);
                                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["TgtXferStats"])?;
                                    zv13 = v.into();
                                    bytes = r;
                                    let mut zv14 = msgp::ValDefault::val_default(&zv15);
                                    bytes = msgp::wrap(zv14.unmarshal_msg(bytes), &["TgtXferStats"])?;
                                    zv15.insert(zv13, zv14);
                                }
                                zv11 = zv15;
                            }
                            zv12.insert(zv10, zv11);
                        }
                        z.tgt_xfer_stats = zv12;
                    }
                }
                "QStats" => {
                    bytes = msgp::wrap(z.q_stats.unmarshal_msg(bytes), &["QStats"])?;
                }
                "MRFStats" => {
                    bytes = msgp::wrap(z.mrf_stats.unmarshal_msg(bytes), &["MRFStats"])?;
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

impl ReplicationLatency {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 1);
        o = msgp::append_string(o, "UploadHistogram");
        o = msgp::wrap(z.upload_histogram.marshal_msg(o), &[])?;
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "UploadHistogram" => {
                    bytes = msgp::wrap(z.upload_histogram.unmarshal_msg(bytes), &["UploadHistogram"])?;
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

impl ReplicationQueueStats {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 2);
        o = msgp::append_string(o, "Nodes");
        o = msgp::append_array_header(o, z.nodes.len() as u32);
        for zv1 in z.nodes.iter() {
            o = msgp::wrap(zv1.marshal_msg(o), &[])?;
        }
        o = msgp::append_string(o, "Uptime");
        o = msgp::append_int64(o, (*(&z.uptime)) as i64);
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "Nodes" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["Nodes"])?;
                        bytes = r;
                        let mut zv3 = std::mem::take(&mut z.nodes);
                        zv3.clear();
                        for zv4 in 0..n {
                            let mut zv2 = msgp::vec_default(&zv3);
                            bytes = msgp::wrap(zv2.unmarshal_msg(bytes), &["Nodes", &zv4.to_string()])?;
                            zv3.push(zv2);
                        }
                        z.nodes = zv3;
                    }
                }
                "Uptime" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["Uptime"])?;
                    z.uptime = v as _;
                    bytes = r;
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

// MANUAL(msgp_gen): BucketReplicationStat: external type admin_types.TimedErrStats (codec lives in a library not present in go-src)
// MANUAL(msgp_gen): BucketReplicationStats: pointer field with non-Option Rust type BucketReplicationStat
// MANUAL(msgp_gen): RMetricName: Rust alias of String: fields are encoded inline
// MANUAL(msgp_gen): BucketStats: embeds manual type BucketReplicationStats
// MANUAL(msgp_gen): BucketStatsMap: embeds manual type BucketStats

// ===== HAND-PORTED (kept by scripts/msgp_gen.py when it regenerates this file; bodies are 1:1 from the Go *_gen.go) =====


// PORTED(msgp): BucketReplicationStat (Go: map of 14; `Latency` is inlined by the generator as a map of 1
// (`UploadHistogram`); `lt`/`st` are pointers written as nil when absent).
impl BucketReplicationStat {
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 14);
        o = msgp::append_string(o, "ReplicatedSize");
        o = msgp::append_int64(o, z.replicated_size);
        o = msgp::append_string(o, "ReplicaSize");
        o = msgp::append_int64(o, z.replica_size);
        o = msgp::append_string(o, "FailStats");
        o = msgp::wrap(z.fail_stats.marshal_msg(o), &["FailStats"])?;
        o = msgp::append_string(o, "Failed");
        o = msgp::wrap(z.failed.marshal_msg(o), &["Failed"])?;
        o = msgp::append_string(o, "ReplicatedCount");
        o = msgp::append_int64(o, z.replicated_count);
        o = msgp::append_string(o, "Latency");
        o = msgp::append_map_header(o, 1);
        o = msgp::append_string(o, "UploadHistogram");
        o = msgp::wrap(z.latency.upload_histogram.marshal_msg(o), &["Latency", "UploadHistogram"])?;
        o = msgp::append_string(o, "BandWidthLimitInBytesPerSecond");
        o = msgp::append_int64(o, z.band_width_limit_in_bytes_per_second);
        o = msgp::append_string(o, "CurrentBandwidthInBytesPerSecond");
        o = msgp::append_float64(o, z.current_bandwidth_in_bytes_per_second);
        o = msgp::append_string(o, "lt");
        o = msgp::wrap(z.xfer_rate_lrg.marshal_msg(o), &["XferRateLrg"])?;
        o = msgp::append_string(o, "st");
        o = msgp::wrap(z.xfer_rate_sml.marshal_msg(o), &["XferRateSml"])?;
        o = msgp::append_string(o, "PendingSize");
        o = msgp::append_int64(o, z.pending_size);
        o = msgp::append_string(o, "FailedSize");
        o = msgp::append_int64(o, z.failed_size);
        o = msgp::append_string(o, "PendingCount");
        o = msgp::append_int64(o, z.pending_count);
        o = msgp::append_string(o, "FailedCount");
        o = msgp::append_int64(o, z.failed_count);
        Ok(o)
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut n, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "ReplicatedSize" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["ReplicatedSize"])?;
                    z.replicated_size = v;
                    bytes = r;
                }
                "ReplicaSize" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["ReplicaSize"])?;
                    z.replica_size = v;
                    bytes = r;
                }
                "FailStats" => bytes = msgp::wrap(z.fail_stats.unmarshal_msg(bytes), &["FailStats"])?,
                "Failed" => bytes = msgp::wrap(z.failed.unmarshal_msg(bytes), &["Failed"])?,
                "ReplicatedCount" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["ReplicatedCount"])?;
                    z.replicated_count = v;
                    bytes = r;
                }
                "Latency" => {
                    let (mut m, mut r) = msgp::wrap(msgp::read_map_header_bytes(bytes), &["Latency"])?;
                    while m > 0 {
                        m -= 1;
                        let (f2, r2) = msgp::wrap(msgp::read_map_key_zc(r), &["Latency"])?;
                        r = r2;
                        match msgp::unsafe_string(f2) {
                            "UploadHistogram" => r = msgp::wrap(z.latency.upload_histogram.unmarshal_msg(r), &["Latency", "UploadHistogram"])?,
                            _ => r = msgp::wrap(msgp::skip(r), &["Latency"])?,
                        }
                    }
                    bytes = r;
                }
                "BandWidthLimitInBytesPerSecond" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["BandWidthLimitInBytesPerSecond"])?;
                    z.band_width_limit_in_bytes_per_second = v;
                    bytes = r;
                }
                "CurrentBandwidthInBytesPerSecond" => {
                    let (v, r) = msgp::wrap(msgp::read_float64_bytes(bytes), &["CurrentBandwidthInBytesPerSecond"])?;
                    z.current_bandwidth_in_bytes_per_second = v;
                    bytes = r;
                }
                "lt" => {
                    if msgp::is_nil(bytes) {
                        bytes = msgp::wrap(msgp::read_nil_bytes(bytes), &[])?;
                        *z.xfer_rate_lrg = XferStats::default();
                    } else {
                        bytes = msgp::wrap(z.xfer_rate_lrg.unmarshal_msg(bytes), &["XferRateLrg"])?;
                    }
                }
                "st" => {
                    if msgp::is_nil(bytes) {
                        bytes = msgp::wrap(msgp::read_nil_bytes(bytes), &[])?;
                        *z.xfer_rate_sml = XferStats::default();
                    } else {
                        bytes = msgp::wrap(z.xfer_rate_sml.unmarshal_msg(bytes), &["XferRateSml"])?;
                    }
                }
                "PendingSize" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["PendingSize"])?;
                    z.pending_size = v;
                    bytes = r;
                }
                "FailedSize" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["FailedSize"])?;
                    z.failed_size = v;
                    bytes = r;
                }
                "PendingCount" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["PendingCount"])?;
                    z.pending_count = v;
                    bytes = r;
                }
                "FailedCount" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["FailedCount"])?;
                    z.failed_count = v;
                    bytes = r;
                }
                _ => bytes = msgp::wrap(msgp::skip(bytes), &[])?,
            }
        }
        Ok(bytes)
    }
}

// PORTED(msgp): BucketReplicationStats (Go: map of 11; `Stats` is map[string]*BucketReplicationStat, a nil
// entry is dropped on decode because the Rust map holds values).
impl BucketReplicationStats {
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 11);
        o = msgp::append_string(o, "Stats");
        o = msgp::append_map_header(o, z.stats.len() as u32);
        for (k, v) in z.stats.iter() {
            o = msgp::append_string(o, k);
            o = msgp::wrap(v.marshal_msg(o), &["Stats", k])?;
        }
        o = msgp::append_string(o, "ReplicatedSize");
        o = msgp::append_int64(o, z.replicated_size);
        o = msgp::append_string(o, "ReplicaSize");
        o = msgp::append_int64(o, z.replica_size);
        o = msgp::append_string(o, "Failed");
        o = msgp::wrap(z.failed.marshal_msg(o), &["Failed"])?;
        o = msgp::append_string(o, "ReplicatedCount");
        o = msgp::append_int64(o, z.replicated_count);
        o = msgp::append_string(o, "ReplicaCount");
        o = msgp::append_int64(o, z.replica_count);
        o = msgp::append_string(o, "QStat");
        o = msgp::wrap(z.q_stat.marshal_msg(o), &["QStat"])?;
        o = msgp::append_string(o, "PendingSize");
        o = msgp::append_int64(o, z.pending_size);
        o = msgp::append_string(o, "FailedSize");
        o = msgp::append_int64(o, z.failed_size);
        o = msgp::append_string(o, "PendingCount");
        o = msgp::append_int64(o, z.pending_count);
        o = msgp::append_string(o, "FailedCount");
        o = msgp::append_int64(o, z.failed_count);
        Ok(o)
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut n, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "Stats" => {
                    let (mut m, mut r) = msgp::wrap(msgp::read_map_header_bytes(bytes), &["Stats"])?;
                    z.stats.clear();
                    while m > 0 {
                        m -= 1;
                        let (k, r2) = msgp::wrap(msgp::read_string_bytes(r), &["Stats"])?;
                        r = r2;
                        if msgp::is_nil(r) {
                            r = msgp::wrap(msgp::read_nil_bytes(r), &["Stats", &k])?;
                            continue;
                        }
                        let mut v = BucketReplicationStat::default();
                        r = msgp::wrap(v.unmarshal_msg(r), &["Stats", &k])?;
                        z.stats.insert(k, v);
                    }
                    bytes = r;
                }
                "ReplicatedSize" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["ReplicatedSize"])?;
                    z.replicated_size = v;
                    bytes = r;
                }
                "ReplicaSize" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["ReplicaSize"])?;
                    z.replica_size = v;
                    bytes = r;
                }
                "Failed" => bytes = msgp::wrap(z.failed.unmarshal_msg(bytes), &["Failed"])?,
                "ReplicatedCount" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["ReplicatedCount"])?;
                    z.replicated_count = v;
                    bytes = r;
                }
                "ReplicaCount" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["ReplicaCount"])?;
                    z.replica_count = v;
                    bytes = r;
                }
                "QStat" => bytes = msgp::wrap(z.q_stat.unmarshal_msg(bytes), &["QStat"])?,
                "PendingSize" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["PendingSize"])?;
                    z.pending_size = v;
                    bytes = r;
                }
                "FailedSize" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["FailedSize"])?;
                    z.failed_size = v;
                    bytes = r;
                }
                "PendingCount" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["PendingCount"])?;
                    z.pending_count = v;
                    bytes = r;
                }
                "FailedCount" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["FailedCount"])?;
                    z.failed_count = v;
                    bytes = r;
                }
                _ => bytes = msgp::wrap(msgp::skip(bytes), &[])?,
            }
        }
        Ok(bytes)
    }
}

// PORTED(msgp): BucketStats (Go: map of 4; `QueueStats` is inlined by the generator as the map of 2
// {Nodes, Uptime} that ReplicationQueueStats itself writes).
impl BucketStats {
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 4);
        o = msgp::append_string(o, "Uptime");
        o = msgp::append_int64(o, z.uptime);
        o = msgp::append_string(o, "ReplicationStats");
        o = msgp::wrap(z.replication_stats.marshal_msg(o), &["ReplicationStats"])?;
        o = msgp::append_string(o, "QueueStats");
        o = msgp::append_map_header(o, 2);
        o = msgp::append_string(o, "Nodes");
        o = msgp::append_array_header(o, z.queue_stats.nodes.len() as u32);
        for (i, nd) in z.queue_stats.nodes.iter().enumerate() {
            o = msgp::wrap(nd.marshal_msg(o), &["QueueStats", "Nodes", &i.to_string()])?;
        }
        o = msgp::append_string(o, "Uptime");
        o = msgp::append_int64(o, z.queue_stats.uptime);
        o = msgp::append_string(o, "ProxyStats");
        o = msgp::wrap(z.proxy_stats.marshal_msg(o), &["ProxyStats"])?;
        Ok(o)
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut n, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "Uptime" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["Uptime"])?;
                    z.uptime = v;
                    bytes = r;
                }
                "ReplicationStats" => bytes = msgp::wrap(z.replication_stats.unmarshal_msg(bytes), &["ReplicationStats"])?,
                "QueueStats" => bytes = msgp::wrap(z.queue_stats.unmarshal_msg(bytes), &["QueueStats"])?,
                "ProxyStats" => bytes = msgp::wrap(z.proxy_stats.unmarshal_msg(bytes), &["ProxyStats"])?,
                _ => bytes = msgp::wrap(msgp::skip(bytes), &[])?,
            }
        }
        Ok(bytes)
    }
}

// PORTED(msgp): BucketStatsMap (Go: map of 2, Stats map[string]BucketStats, Timestamp time.Time)
impl BucketStatsMap {
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 2);
        o = msgp::append_string(o, "Stats");
        o = msgp::append_map_header(o, z.stats.len() as u32);
        for (k, v) in z.stats.iter() {
            o = msgp::append_string(o, k);
            o = msgp::wrap(v.marshal_msg(o), &["Stats", k])?;
        }
        o = msgp::append_string(o, "Timestamp");
        o = msgp::append_go_time(o, z.timestamp);
        Ok(o)
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut n, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "Stats" => {
                    let (mut m, mut r) = msgp::wrap(msgp::read_map_header_bytes(bytes), &["Stats"])?;
                    z.stats.clear();
                    while m > 0 {
                        m -= 1;
                        let (k, r2) = msgp::wrap(msgp::read_string_bytes(r), &["Stats"])?;
                        let mut v = BucketStats::default();
                        r = msgp::wrap(v.unmarshal_msg(r2), &["Stats", &k])?;
                        z.stats.insert(k, v);
                    }
                    bytes = r;
                }
                "Timestamp" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["Timestamp"])?;
                    z.timestamp = v;
                    bytes = r;
                }
                _ => bytes = msgp::wrap(msgp::skip(bytes), &[])?,
            }
        }
        Ok(bytes)
    }
}

// PORTED(msgp): RMetricName is a Go string type; the Rust alias of String cannot carry methods, so the codec
// is a pair of free functions.
pub fn r_metric_name_marshal_msg(r_metric_name: &RMetricName, bytes: Vec<u8>) -> Result<Vec<u8>> {
    Ok(msgp::append_string(bytes, r_metric_name))
}
