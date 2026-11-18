//! PORT OF go-src/cmd/erasure-server-pool-decom_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![warn(unused_must_use)] #![allow(unused_assignments)]
use super::*;
use crate::prelude::*;

impl PoolDecommissionInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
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
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "st" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["StartTime"])?;
                    z.start_time = v;
                    bts = r;
                }
                "ss" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["StartSize"])?;
                    z.start_size = v as _;
                    bts = r;
                }
                "ts" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["TotalSize"])?;
                    z.total_size = v as _;
                    bts = r;
                }
                "cs" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["CurrentSize"])?;
                    z.current_size = v as _;
                    bts = r;
                }
                "cmp" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["Complete"])?;
                    z.complete = v;
                    bts = r;
                }
                "fl" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["Failed"])?;
                    z.failed = v;
                    bts = r;
                }
                "cnl" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["Canceled"])?;
                    z.canceled = v;
                    bts = r;
                }
                "bkts" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["QueuedBuckets"])?;
                        bts = r;
                        let mut zv4 = std::mem::take(&mut z.queued_buckets);
                        zv4.clear();
                        for zv5 in 0..n {
                            let mut zv3 = msgp::vec_default(&zv4);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["QueuedBuckets", &zv5.to_string()])?;
                            zv3 = v.into();
                            bts = r;
                            zv4.push(zv3);
                        }
                        z.queued_buckets = zv4;
                    }
                }
                "dbkts" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["DecommissionedBuckets"])?;
                        bts = r;
                        let mut zv7 = std::mem::take(&mut z.decommissioned_buckets);
                        zv7.clear();
                        for zv8 in 0..n {
                            let mut zv6 = msgp::vec_default(&zv7);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["DecommissionedBuckets", &zv8.to_string()])?;
                            zv6 = v.into();
                            bts = r;
                            zv7.push(zv6);
                        }
                        z.decommissioned_buckets = zv7;
                    }
                }
                "bkt" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Bucket"])?;
                    z.bucket = v.into();
                    bts = r;
                }
                "pfx" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Prefix"])?;
                    z.prefix = v.into();
                    bts = r;
                }
                "obj" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Object"])?;
                    z.object = v.into();
                    bts = r;
                }
                "id" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["ItemsDecommissioned"])?;
                    z.items_decommissioned = v as _;
                    bts = r;
                }
                "idf" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["ItemsDecommissionFailed"])?;
                    z.items_decommission_failed = v as _;
                    bts = r;
                }
                "bd" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["BytesDone"])?;
                    z.bytes_done = v as _;
                    bts = r;
                }
                "bf" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["BytesFailed"])?;
                    z.bytes_failed = v as _;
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

impl PoolStatus {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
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
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "id" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bts), &["ID"])?;
                    z.id = v as _;
                    bts = r;
                }
                "cl" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["CmdLine"])?;
                    z.cmd_line = v.into();
                    bts = r;
                }
                "lu" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["LastUpdate"])?;
                    z.last_update = v;
                    bts = r;
                }
                "dec" => {
                    if msgp::is_nil(bts) {
                        bts = msgp::read_nil_bytes(bts)?;
                        z.decommission = None;
                    } else {
                        let mut zv2 = msgp::opt_default(&z.decommission);
                        bts = msgp::wrap(zv2.unmarshal_msg(bts), &["Decommission"])?;
                        z.decommission = Some(zv2);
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

impl DecomError {

}

impl PoolMeta {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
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
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "v" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bts), &["Version"])?;
                    z.version = v as _;
                    bts = r;
                }
                "pls" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["Pools"])?;
                        bts = r;
                        let mut zv3 = std::mem::take(&mut z.pools);
                        zv3.clear();
                        for zv4 in 0..n {
                            let mut zv2 = msgp::vec_default(&zv3);
                            bts = msgp::wrap(zv2.unmarshal_msg(bts), &["Pools", &zv4.to_string()])?;
                            zv3.push(zv2);
                        }
                        z.pools = zv3;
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

impl PoolSpaceInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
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
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "Free" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["Free"])?;
                    z.free = v as _;
                    bts = r;
                }
                "Total" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["Total"])?;
                    z.total = v as _;
                    bts = r;
                }
                "Used" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["Used"])?;
                    z.used = v as _;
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

