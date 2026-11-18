//! PORT OF go-src/cmd/erasure-server-pool-rebalance_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![warn(unused_must_use)] #![allow(unused_assignments)]
use super::*;
use crate::prelude::*;

impl RebalSaveOpts {
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = bytes;
        o = msgp::append_uint8(o, (*(&self.0)) as u8);
        Ok(o)
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let mut bytes = bytes;
        let (v, r) = msgp::wrap(msgp::read_uint8_bytes(bytes), &["rebalSaveOpts"])?;
        self.0 = v as _;
        bytes = r;
        Ok(bytes)
    }
}

impl RebalStatus {
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = bytes;
        o = msgp::append_uint8(o, (*(&self.0)) as u8);
        Ok(o)
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let mut bytes = bytes;
        let (v, r) = msgp::wrap(msgp::read_uint8_bytes(bytes), &["rebalStatus"])?;
        self.0 = v as _;
        bytes = r;
        Ok(bytes)
    }
}

impl RebalanceInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 3);
        o = msgp::append_string(o, "startTs");
        o = msgp::append_go_time(o, (*(&z.start_time)).clone());
        o = msgp::append_string(o, "stopTs");
        o = msgp::append_go_time(o, (*(&z.end_time)).clone());
        o = msgp::append_string(o, "status");
        o = msgp::wrap(z.status.marshal_msg(o), &[])?;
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
                "startTs" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["StartTime"])?;
                    z.start_time = v;
                    bytes = r;
                }
                "stopTs" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["EndTime"])?;
                    z.end_time = v;
                    bytes = r;
                }
                "status" => {
                    bytes = msgp::wrap(z.status.unmarshal_msg(bytes), &["Status"])?;
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

impl RebalanceMeta {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 4);
        o = msgp::append_string(o, "stopTs");
        o = msgp::append_go_time(o, (*(&z.stopped_at)).clone());
        o = msgp::append_string(o, "id");
        o = msgp::append_string(o, &z.id);
        o = msgp::append_string(o, "pf");
        o = msgp::append_float64(o, *(&z.percent_free_goal) as f64);
        o = msgp::append_string(o, "rss");
        o = msgp::append_array_header(o, z.pool_stats.len() as u32);
        for zv1 in z.pool_stats.iter() {
            match zv1.as_ref() {
                None => { o = msgp::append_nil(o); }
                Some(zv2) => {
                o = msgp::wrap(zv2.marshal_msg(o), &[])?;
                }
            }
        }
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
                "stopTs" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["StoppedAt"])?;
                    z.stopped_at = v;
                    bytes = r;
                }
                "id" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["ID"])?;
                    z.id = v.into();
                    bytes = r;
                }
                "pf" => {
                    let (v, r) = msgp::wrap(msgp::read_float64_bytes(bytes), &["PercentFreeGoal"])?;
                    z.percent_free_goal = v as _;
                    bytes = r;
                }
                "rss" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["PoolStats"])?;
                        bytes = r;
                        let mut zv4 = std::mem::take(&mut z.pool_stats);
                        zv4.clear();
                        for zv5 in 0..n {
                            let mut zv3 = msgp::vec_default(&zv4);
                            if msgp::is_nil(bytes) {
                                bytes = msgp::read_nil_bytes(bytes)?;
                                zv3 = None;
                            } else {
                                let mut zv6 = msgp::opt_default(&zv3);
                                bytes = msgp::wrap(zv6.unmarshal_msg(bytes), &["PoolStats", &zv5.to_string()])?;
                                zv3 = Some(zv6);
                            }
                            zv4.push(zv3);
                        }
                        z.pool_stats = zv4;
                    }
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

impl RebalanceMetric {

}

impl RebalanceMetrics {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let _z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 0);
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let _z = self;
        let (mut zb0001, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

impl RebalanceStats {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 11);
        o = msgp::append_string(o, "ifs");
        o = msgp::append_uint64(o, (*(&z.init_free_space)) as u64);
        o = msgp::append_string(o, "ic");
        o = msgp::append_uint64(o, (*(&z.init_capacity)) as u64);
        o = msgp::append_string(o, "bus");
        o = msgp::append_array_header(o, z.buckets.len() as u32);
        for zv1 in z.buckets.iter() {
            o = msgp::append_string(o, zv1);
        }
        o = msgp::append_string(o, "rbs");
        o = msgp::append_array_header(o, z.rebalanced_buckets.len() as u32);
        for zv2 in z.rebalanced_buckets.iter() {
            o = msgp::append_string(o, zv2);
        }
        o = msgp::append_string(o, "bu");
        o = msgp::append_string(o, &z.bucket);
        o = msgp::append_string(o, "ob");
        o = msgp::append_string(o, &z.object);
        o = msgp::append_string(o, "no");
        o = msgp::append_uint64(o, (*(&z.num_objects)) as u64);
        o = msgp::append_string(o, "nv");
        o = msgp::append_uint64(o, (*(&z.num_versions)) as u64);
        o = msgp::append_string(o, "bs");
        o = msgp::append_uint64(o, (*(&z.bytes)) as u64);
        o = msgp::append_string(o, "par");
        o = msgp::append_bool(o, *(&z.participating));
        o = msgp::append_string(o, "inf");
        o = msgp::wrap(z.info.marshal_msg(o), &[])?;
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
                "ifs" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bts), &["InitFreeSpace"])?;
                    z.init_free_space = v as _;
                    bts = r;
                }
                "ic" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bts), &["InitCapacity"])?;
                    z.init_capacity = v as _;
                    bts = r;
                }
                "bus" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["Buckets"])?;
                        bts = r;
                        let mut zv4 = std::mem::take(&mut z.buckets);
                        zv4.clear();
                        for zv5 in 0..n {
                            let mut zv3 = msgp::vec_default(&zv4);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Buckets", &zv5.to_string()])?;
                            zv3 = v.into();
                            bts = r;
                            zv4.push(zv3);
                        }
                        z.buckets = zv4;
                    }
                }
                "rbs" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["RebalancedBuckets"])?;
                        bts = r;
                        let mut zv7 = std::mem::take(&mut z.rebalanced_buckets);
                        zv7.clear();
                        for zv8 in 0..n {
                            let mut zv6 = msgp::vec_default(&zv7);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["RebalancedBuckets", &zv8.to_string()])?;
                            zv6 = v.into();
                            bts = r;
                            zv7.push(zv6);
                        }
                        z.rebalanced_buckets = zv7;
                    }
                }
                "bu" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Bucket"])?;
                    z.bucket = v.into();
                    bts = r;
                }
                "ob" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Object"])?;
                    z.object = v.into();
                    bts = r;
                }
                "no" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bts), &["NumObjects"])?;
                    z.num_objects = v as _;
                    bts = r;
                }
                "nv" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bts), &["NumVersions"])?;
                    z.num_versions = v as _;
                    bts = r;
                }
                "bs" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bts), &["Bytes"])?;
                    z.bytes = v as _;
                    bts = r;
                }
                "par" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["Participating"])?;
                    z.participating = v;
                    bts = r;
                }
                "inf" => {
                    bts = msgp::wrap(z.info.unmarshal_msg(bts), &["Info"])?;
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

// MANUAL(msgp_gen): rstats: named slice type []*rebalanceStats (needs a manual codec)

// ===== HAND-PORTED (kept by scripts/msgp_gen.py when it regenerates this file; bodies are 1:1 from the Go *_gen.go) =====

// PORTED(msgp): rstats is a Go slice type ([]*rebalanceStats); the Rust alias of Vec<Option<rebalanceStats>>
// cannot carry methods, so the codec is a pair of free functions. A nil element is a msgpack nil.
pub fn rstats_marshal_msg(z: &Rstats, bytes: Vec<u8>) -> Result<Vec<u8>> {
    let mut o = bytes;
    o = msgp::append_array_header(o, z.len() as u32);
    for (i, v) in z.iter().enumerate() {
        match v {
            None => o = msgp::append_nil(o),
            Some(s) => o = msgp::wrap(s.marshal_msg(o), &[&i.to_string()])?,
        }
    }
    Ok(o)
}

pub fn rstats_unmarshal_msg<'a>(z: &mut Rstats, bytes: &'a [u8]) -> Result<&'a [u8]> {
    let (n, mut bytes) = msgp::wrap(msgp::read_array_header_bytes(bytes), &[])?;
    if n as usize > bytes.len() {
        return Err(msgp::err_short_bytes());
    }
    z.clear();
    for i in 0..n {
        if msgp::is_nil(bytes) {
            bytes = msgp::read_nil_bytes(bytes)?;
            z.push(None);
        } else {
            let mut s = RebalanceStats::default();
            bytes = msgp::wrap(s.unmarshal_msg(bytes), &[&i.to_string()])?;
            z.push(Some(s));
        }
    }
    Ok(bytes)
}
