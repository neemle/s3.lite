//! PORT OF go-src/cmd/erasure-server-pool-decom_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![warn(unused_must_use)] #![allow(unused_assignments)]
use super::*;
use crate::prelude::*;

impl PoolDecommissionInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 16);
        o = msgp::append_string(o, "st");
        o = msgp::append_go_time(o, (*(&z.start_time)).clone());
        o = msgp::append_string(o, "ss");
        o = msgp::append_int64(o, (*(&z.start_size)) as i64);
        o = msgp::append_string(o, "ts");
        o = msgp::append_int64(o, (*(&z.total_size)) as i64);
        o = msgp::append_string(o, "cs");
        o = msgp::append_int64(o, (*(&z.current_size)) as i64);
        o = msgp::append_string(o, "cmp");
        o = msgp::append_bool(o, *(&z.complete));
        o = msgp::append_string(o, "fl");
        o = msgp::append_bool(o, *(&z.failed));
        o = msgp::append_string(o, "cnl");
        o = msgp::append_bool(o, *(&z.canceled));
        o = msgp::append_string(o, "bkts");
        o = msgp::append_array_header(o, z.queued_buckets.len() as u32);
        for zv1 in z.queued_buckets.iter() {
            o = msgp::append_string(o, zv1);
        }
        o = msgp::append_string(o, "dbkts");
        o = msgp::append_array_header(o, z.decommissioned_buckets.len() as u32);
        for zv2 in z.decommissioned_buckets.iter() {
            o = msgp::append_string(o, zv2);
        }
        o = msgp::append_string(o, "bkt");
        o = msgp::append_string(o, &z.bucket);
        o = msgp::append_string(o, "pfx");
        o = msgp::append_string(o, &z.prefix);
        o = msgp::append_string(o, "obj");
        o = msgp::append_string(o, &z.object);
        o = msgp::append_string(o, "id");
        o = msgp::append_int64(o, (*(&z.items_decommissioned)) as i64);
        o = msgp::append_string(o, "idf");
        o = msgp::append_int64(o, (*(&z.items_decommission_failed)) as i64);
        o = msgp::append_string(o, "bd");
        o = msgp::append_int64(o, (*(&z.bytes_done)) as i64);
        o = msgp::append_string(o, "bf");
        o = msgp::append_int64(o, (*(&z.bytes_failed)) as i64);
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
                "st" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["StartTime"])?;
                    z.start_time = v;
                    bytes = r;
                }
                "ss" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["StartSize"])?;
                    z.start_size = v as _;
                    bytes = r;
                }
                "ts" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["TotalSize"])?;
                    z.total_size = v as _;
                    bytes = r;
                }
                "cs" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["CurrentSize"])?;
                    z.current_size = v as _;
                    bytes = r;
                }
                "cmp" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["Complete"])?;
                    z.complete = v;
                    bytes = r;
                }
                "fl" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["Failed"])?;
                    z.failed = v;
                    bytes = r;
                }
                "cnl" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["Canceled"])?;
                    z.canceled = v;
                    bytes = r;
                }
                "bkts" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["QueuedBuckets"])?;
                        bytes = r;
                        let mut zv4 = std::mem::take(&mut z.queued_buckets);
                        zv4.clear();
                        for zv5 in 0..n {
                            let mut zv3 = msgp::vec_default(&zv4);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["QueuedBuckets", &zv5.to_string()])?;
                            zv3 = v.into();
                            bytes = r;
                            zv4.push(zv3);
                        }
                        z.queued_buckets = zv4;
                    }
                }
                "dbkts" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["DecommissionedBuckets"])?;
                        bytes = r;
                        let mut zv7 = std::mem::take(&mut z.decommissioned_buckets);
                        zv7.clear();
                        for zv8 in 0..n {
                            let mut zv6 = msgp::vec_default(&zv7);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["DecommissionedBuckets", &zv8.to_string()])?;
                            zv6 = v.into();
                            bytes = r;
                            zv7.push(zv6);
                        }
                        z.decommissioned_buckets = zv7;
                    }
                }
                "bkt" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Bucket"])?;
                    z.bucket = v.into();
                    bytes = r;
                }
                "pfx" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Prefix"])?;
                    z.prefix = v.into();
                    bytes = r;
                }
                "obj" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Object"])?;
                    z.object = v.into();
                    bytes = r;
                }
                "id" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["ItemsDecommissioned"])?;
                    z.items_decommissioned = v as _;
                    bytes = r;
                }
                "idf" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["ItemsDecommissionFailed"])?;
                    z.items_decommission_failed = v as _;
                    bytes = r;
                }
                "bd" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["BytesDone"])?;
                    z.bytes_done = v as _;
                    bytes = r;
                }
                "bf" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["BytesFailed"])?;
                    z.bytes_failed = v as _;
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

impl PoolStatus {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 4);
        o = msgp::append_string(o, "id");
        o = msgp::append_int(o, (*(&z.id)) as i64);
        o = msgp::append_string(o, "cl");
        o = msgp::append_string(o, &z.cmd_line);
        o = msgp::append_string(o, "lu");
        o = msgp::append_go_time(o, (*(&z.last_update)).clone());
        o = msgp::append_string(o, "dec");
        match z.decommission.as_ref() {
            None => { o = msgp::append_nil(o); }
            Some(zv1) => {
            o = msgp::wrap(zv1.marshal_msg(o), &[])?;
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
                "id" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bytes), &["ID"])?;
                    z.id = v as _;
                    bytes = r;
                }
                "cl" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["CmdLine"])?;
                    z.cmd_line = v.into();
                    bytes = r;
                }
                "lu" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["LastUpdate"])?;
                    z.last_update = v;
                    bytes = r;
                }
                "dec" => {
                    if msgp::is_nil(bytes) {
                        bytes = msgp::read_nil_bytes(bytes)?;
                        z.decommission = None;
                    } else {
                        let mut zv2 = msgp::opt_default(&z.decommission);
                        bytes = msgp::wrap(zv2.unmarshal_msg(bytes), &["Decommission"])?;
                        z.decommission = Some(zv2);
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

impl DecomError {

}

impl PoolMeta {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 2);
        o = msgp::append_string(o, "v");
        o = msgp::append_int(o, (*(&z.version)) as i64);
        o = msgp::append_string(o, "pls");
        o = msgp::append_array_header(o, z.pools.len() as u32);
        for zv1 in z.pools.iter() {
            o = msgp::wrap(zv1.marshal_msg(o), &[])?;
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
                "v" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bytes), &["Version"])?;
                    z.version = v as _;
                    bytes = r;
                }
                "pls" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["Pools"])?;
                        bytes = r;
                        let mut zv3 = std::mem::take(&mut z.pools);
                        zv3.clear();
                        for zv4 in 0..n {
                            let mut zv2 = msgp::vec_default(&zv3);
                            bytes = msgp::wrap(zv2.unmarshal_msg(bytes), &["Pools", &zv4.to_string()])?;
                            zv3.push(zv2);
                        }
                        z.pools = zv3;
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

impl PoolSpaceInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 3);
        o = msgp::append_string(o, "Free");
        o = msgp::append_int64(o, (*(&z.free)) as i64);
        o = msgp::append_string(o, "Total");
        o = msgp::append_int64(o, (*(&z.total)) as i64);
        o = msgp::append_string(o, "Used");
        o = msgp::append_int64(o, (*(&z.used)) as i64);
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
                "Free" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["Free"])?;
                    z.free = v as _;
                    bytes = r;
                }
                "Total" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["Total"])?;
                    z.total = v as _;
                    bytes = r;
                }
                "Used" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["Used"])?;
                    z.used = v as _;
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

