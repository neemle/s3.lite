//! msgp codecs of the replication vocabulary; moved here with the types from the cmd `*_gen.rs` files.
#![warn(unused_must_use)] #![allow(unused_assignments)]
use super::*;

impl ReplicateDecision {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let _z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 0);
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let _z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl ReplicationState {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 10);
        o = msgp::append_string(o, "ReplicaTimeStamp");
        o = msgp::append_go_time(o, (*(&z.replica_time_stamp)).clone());
        o = msgp::append_string(o, "ReplicaStatus");
        o = msgp::append_string(o, &z.replica_status.0);
        o = msgp::append_string(o, "DeleteMarker");
        o = msgp::append_bool(o, *(&z.delete_marker));
        o = msgp::append_string(o, "ReplicationTimeStamp");
        o = msgp::append_go_time(o, (*(&z.replication_time_stamp)).clone());
        o = msgp::append_string(o, "ReplicationStatusInternal");
        o = msgp::append_string(o, &z.replication_status_internal);
        o = msgp::append_string(o, "VersionPurgeStatusInternal");
        o = msgp::append_string(o, &z.version_purge_status_internal);
        o = msgp::append_string(o, "ReplicateDecisionStr");
        o = msgp::append_string(o, &z.replicate_decision_str);
        o = msgp::append_string(o, "Targets");
        o = msgp::append_map_header(o, z.targets.len() as u32);
        for (zv1, zv2) in z.targets.iter() {
            o = msgp::append_string(o, zv1);
            o = msgp::append_string(o, &(zv2).0);
        }
        o = msgp::append_string(o, "PurgeTargets");
        o = msgp::append_map_header(o, z.purge_targets.len() as u32);
        for (zv3, zv4) in z.purge_targets.iter() {
            o = msgp::append_string(o, zv3);
            o = msgp::append_string(o, &(zv4).0);
        }
        o = msgp::append_string(o, "ResetStatusesMap");
        o = msgp::append_map_header(o, z.reset_statuses_map.len() as u32);
        for (zv5, zv6) in z.reset_statuses_map.iter() {
            o = msgp::append_string(o, zv5);
            o = msgp::append_string(o, zv6);
        }
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "ReplicaTimeStamp" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["ReplicaTimeStamp"])?;
                    z.replica_time_stamp = v;
                    bts = r;
                }
                "ReplicaStatus" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["ReplicaStatus"])?;
                    z.replica_status.0 = v.into();
                    bts = r;
                }
                "DeleteMarker" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["DeleteMarker"])?;
                    z.delete_marker = v;
                    bts = r;
                }
                "ReplicationTimeStamp" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["ReplicationTimeStamp"])?;
                    z.replication_time_stamp = v;
                    bts = r;
                }
                "ReplicationStatusInternal" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["ReplicationStatusInternal"])?;
                    z.replication_status_internal = v.into();
                    bts = r;
                }
                "VersionPurgeStatusInternal" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["VersionPurgeStatusInternal"])?;
                    z.version_purge_status_internal = v.into();
                    bts = r;
                }
                "ReplicateDecisionStr" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["ReplicateDecisionStr"])?;
                    z.replicate_decision_str = v.into();
                    bts = r;
                }
                "Targets" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_map_header_bytes(bts), &["Targets"])?;
                        bts = r;
                        let mut zv9 = std::mem::take(&mut z.targets);
                        zv9.clear();
                        for _ in 0..n {
                            let mut zv7 = msgp::KeyDefault::key_default(&zv9);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Targets"])?;
                            zv7 = v.into();
                            bts = r;
                            let mut zv8 = msgp::ValDefault::val_default(&zv9);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Targets"])?;
                            zv8.0 = v.into();
                            bts = r;
                            zv9.insert(zv7, zv8);
                        }
                        z.targets = zv9;
                    }
                }
                "PurgeTargets" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_map_header_bytes(bts), &["PurgeTargets"])?;
                        bts = r;
                        let mut zv12 = std::mem::take(&mut z.purge_targets);
                        zv12.clear();
                        for _ in 0..n {
                            let mut zv10 = msgp::KeyDefault::key_default(&zv12);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["PurgeTargets"])?;
                            zv10 = v.into();
                            bts = r;
                            let mut zv11 = msgp::ValDefault::val_default(&zv12);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["PurgeTargets"])?;
                            zv11.0 = v.into();
                            bts = r;
                            zv12.insert(zv10, zv11);
                        }
                        z.purge_targets = zv12;
                    }
                }
                "ResetStatusesMap" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_map_header_bytes(bts), &["ResetStatusesMap"])?;
                        bts = r;
                        let mut zv15 = std::mem::take(&mut z.reset_statuses_map);
                        zv15.clear();
                        for _ in 0..n {
                            let mut zv13 = msgp::KeyDefault::key_default(&zv15);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["ResetStatusesMap"])?;
                            zv13 = v.into();
                            bts = r;
                            let mut zv14 = msgp::ValDefault::val_default(&zv15);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["ResetStatusesMap"])?;
                            zv14 = v.into();
                            bts = r;
                            zv15.insert(zv13, zv14);
                        }
                        z.reset_statuses_map = zv15;
                    }
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl ResyncDecision {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let _z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 0);
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let _z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl ResyncTargetDecision {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 3);
        o = msgp::append_string(o, "Replicate");
        o = msgp::append_bool(o, *(&z.replicate));
        o = msgp::append_string(o, "ResetID");
        o = msgp::append_string(o, &z.reset_id);
        o = msgp::append_string(o, "ResetBeforeDate");
        o = msgp::append_go_time(o, (*(&z.reset_before_date)).clone());
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "Replicate" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["Replicate"])?;
                    z.replicate = v;
                    bts = r;
                }
                "ResetID" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["ResetID"])?;
                    z.reset_id = v.into();
                    bts = r;
                }
                "ResetBeforeDate" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["ResetBeforeDate"])?;
                    z.reset_before_date = v;
                    bts = r;
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl ActiveWorkerStat {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 3);
        o = msgp::append_string(o, "Curr");
        o = msgp::append_int(o, (*(&z.curr)) as i64);
        o = msgp::append_string(o, "Avg");
        o = msgp::append_float32(o, *(&z.avg) as f32);
        o = msgp::append_string(o, "Max");
        o = msgp::append_int(o, (*(&z.max)) as i64);
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "Curr" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bts), &["Curr"])?;
                    z.curr = v as _;
                    bts = r;
                }
                "Avg" => {
                    let (v, r) = msgp::wrap(msgp::read_float32_bytes(bts), &["Avg"])?;
                    z.avg = v as _;
                    bts = r;
                }
                "Max" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bts), &["Max"])?;
                    z.max = v as _;
                    bts = r;
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl InQueueMetric {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 3);
        o = msgp::append_string(o, "cq");
        o = msgp::wrap(z.curr.marshal_msg(o), &[])?;
        o = msgp::append_string(o, "aq");
        o = msgp::wrap(z.avg.marshal_msg(o), &[])?;
        o = msgp::append_string(o, "pq");
        o = msgp::wrap(z.max.marshal_msg(o), &[])?;
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "cq" => {
                    bts = msgp::wrap(z.curr.unmarshal_msg(bts), &["Curr"])?;
                }
                "aq" => {
                    bts = msgp::wrap(z.avg.unmarshal_msg(bts), &["Avg"])?;
                }
                "pq" => {
                    bts = msgp::wrap(z.max.unmarshal_msg(bts), &["Max"])?;
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl QStat {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 2);
        o = msgp::append_string(o, "Count");
        o = msgp::append_float64(o, *(&z.count) as f64);
        o = msgp::append_string(o, "Bytes");
        o = msgp::append_float64(o, *(&z.bytes) as f64);
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "Count" => {
                    let (v, r) = msgp::wrap(msgp::read_float64_bytes(bts), &["Count"])?;
                    z.count = v as _;
                    bts = r;
                }
                "Bytes" => {
                    let (v, r) = msgp::wrap(msgp::read_float64_bytes(bts), &["Bytes"])?;
                    z.bytes = v as _;
                    bts = r;
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl ReplicationMRFStats {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 3);
        o = msgp::append_string(o, "LastFailedCount");
        o = msgp::append_uint64(o, (*(&z.last_failed_count)) as u64);
        o = msgp::append_string(o, "TotalDroppedCount");
        o = msgp::append_uint64(o, (*(&z.total_dropped_count)) as u64);
        o = msgp::append_string(o, "TotalDroppedBytes");
        o = msgp::append_uint64(o, (*(&z.total_dropped_bytes)) as u64);
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "LastFailedCount" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bts), &["LastFailedCount"])?;
                    z.last_failed_count = v as _;
                    bts = r;
                }
                "TotalDroppedCount" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bts), &["TotalDroppedCount"])?;
                    z.total_dropped_count = v as _;
                    bts = r;
                }
                "TotalDroppedBytes" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bts), &["TotalDroppedBytes"])?;
                    z.total_dropped_bytes = v as _;
                    bts = r;
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl SMA {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 1);
        o = msgp::append_string(o, "CAvg");
        o = msgp::append_float64(o, *(&z.c_avg) as f64);
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "CAvg" => {
                    let (v, r) = msgp::wrap(msgp::read_float64_bytes(bts), &["CAvg"])?;
                    z.c_avg = v as _;
                    bts = r;
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl XferStats {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 4);
        o = msgp::append_string(o, "cr");
        o = msgp::append_float64(o, *(&z.curr) as f64);
        o = msgp::append_string(o, "av");
        o = msgp::append_float64(o, *(&z.avg) as f64);
        o = msgp::append_string(o, "p");
        o = msgp::append_float64(o, *(&z.peak) as f64);
        o = msgp::append_string(o, "n");
        o = msgp::append_int64(o, (*(&z.n)) as i64);
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "cr" => {
                    let (v, r) = msgp::wrap(msgp::read_float64_bytes(bts), &["Curr"])?;
                    z.curr = v as _;
                    bts = r;
                }
                "av" => {
                    let (v, r) = msgp::wrap(msgp::read_float64_bytes(bts), &["Avg"])?;
                    z.avg = v as _;
                    bts = r;
                }
                "p" => {
                    let (v, r) = msgp::wrap(msgp::read_float64_bytes(bts), &["Peak"])?;
                    z.peak = v as _;
                    bts = r;
                }
                "n" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["N"])?;
                    z.n = v as _;
                    bts = r;
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl ReplicationLastHour {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 2);
        o = msgp::append_string(o, "Totals");
        o = msgp::append_array_header(o, z.totals.len() as u32);
        for zv1 in z.totals.iter() {
            o = msgp::wrap(zv1.marshal_msg(o), &[])?;
        }
        o = msgp::append_string(o, "LastMin");
        o = msgp::append_int64(o, (*(&z.last_min)) as i64);
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "Totals" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["Totals"])?;
                        bts = r;
                        if n as usize != z.totals.len() {
                            return Err(Error::new(msgp::ArrayError { wanted: z.totals.len() as u32, got: n }));
                        }
                        for zv2 in 0..n {
                            bts = msgp::wrap(z.totals[zv2 as usize].unmarshal_msg(bts), &["Totals", &zv2.to_string()])?;
                        }
                    }
                }
                "LastMin" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["LastMin"])?;
                    z.last_min = v as _;
                    bts = r;
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl ReplicationLastMinute {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 1);
        o = msgp::append_string(o, "LastMinute");
        o = msgp::wrap(z.last_minute.marshal_msg(o), &[])?;
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "LastMinute" => {
                    bts = msgp::wrap(z.last_minute.unmarshal_msg(bts), &["LastMinute"])?;
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl RStat {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 2);
        o = msgp::append_string(o, "Count");
        o = msgp::append_int64(o, (*(&z.count)) as i64);
        o = msgp::append_string(o, "Bytes");
        o = msgp::append_int64(o, (*(&z.bytes)) as i64);
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "Count" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["Count"])?;
                    z.count = v as _;
                    bts = r;
                }
                "Bytes" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["Bytes"])?;
                    z.bytes = v as _;
                    bts = r;
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl RTimedMetrics {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 4);
        o = msgp::append_string(o, "LastHour");
        o = msgp::wrap(z.last_hour.marshal_msg(o), &[])?;
        o = msgp::append_string(o, "SinceUptime");
        o = msgp::wrap(z.since_uptime.marshal_msg(o), &[])?;
        o = msgp::append_string(o, "LastMinute");
        o = msgp::wrap(z.last_minute.marshal_msg(o), &[])?;
        o = msgp::append_string(o, "ErrCounts");
        o = msgp::append_map_header(o, z.err_counts.len() as u32);
        for (zv1, zv2) in z.err_counts.iter() {
            o = msgp::append_string(o, zv1);
            o = msgp::append_int(o, (*zv2) as i64);
        }
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "LastHour" => {
                    bts = msgp::wrap(z.last_hour.unmarshal_msg(bts), &["LastHour"])?;
                }
                "SinceUptime" => {
                    bts = msgp::wrap(z.since_uptime.unmarshal_msg(bts), &["SinceUptime"])?;
                }
                "LastMinute" => {
                    bts = msgp::wrap(z.last_minute.unmarshal_msg(bts), &["LastMinute"])?;
                }
                "ErrCounts" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_map_header_bytes(bts), &["ErrCounts"])?;
                        bts = r;
                        let mut zv5 = std::mem::take(&mut z.err_counts);
                        zv5.clear();
                        for _ in 0..n {
                            let mut zv3 = msgp::KeyDefault::key_default(&zv5);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["ErrCounts"])?;
                            zv3 = v.into();
                            bts = r;
                            let mut zv4 = msgp::ValDefault::val_default(&zv5);
                            let (v, r) = msgp::wrap(msgp::read_int_bytes(bts), &["ErrCounts"])?;
                            zv4 = v as _;
                            bts = r;
                            zv5.insert(zv3, zv4);
                        }
                        z.err_counts = zv5;
                    }
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}
