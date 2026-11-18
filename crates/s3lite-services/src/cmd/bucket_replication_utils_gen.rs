//! PORT OF go-src/cmd/bucket-replication-utils_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![warn(unused_must_use)] #![allow(unused_assignments)]
use super::*;
use crate::prelude::*;

impl BucketReplicationResyncStatus {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 4);
        o = msgp::append_string(o, "v");
        o = msgp::append_int(o, (*(&z.version)) as i64);
        o = msgp::append_string(o, "brs");
        o = msgp::append_map_header(o, z.targets_map.len() as u32);
        for (zv1, zv2) in z.targets_map.iter() {
            o = msgp::append_string(o, zv1);
            o = msgp::wrap(zv2.marshal_msg(o), &[])?;
        }
        o = msgp::append_string(o, "id");
        o = msgp::append_int(o, (*(&z.id)) as i64);
        o = msgp::append_string(o, "lu");
        o = msgp::append_go_time(o, (*(&z.last_update)).clone());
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
                "brs" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_map_header_bytes(bts), &["TargetsMap"])?;
                        bts = r;
                        let mut zv5 = std::mem::take(&mut z.targets_map);
                        zv5.clear();
                        for _ in 0..n {
                            let mut zv3 = msgp::KeyDefault::key_default(&zv5);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["TargetsMap"])?;
                            zv3 = v.into();
                            bts = r;
                            let mut zv4 = msgp::ValDefault::val_default(&zv5);
                            bts = msgp::wrap(zv4.unmarshal_msg(bts), &["TargetsMap"])?;
                            zv5.insert(zv3, zv4);
                        }
                        z.targets_map = zv5;
                    }
                }
                "id" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bts), &["ID"])?;
                    z.id = v as _;
                    bts = r;
                }
                "lu" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["LastUpdate"])?;
                    z.last_update = v;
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

impl MRFReplicateEntries {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 2);
        o = msgp::append_string(o, "e");
        o = msgp::append_map_header(o, z.entries.len() as u32);
        for (zv1, zv2) in z.entries.iter() {
            o = msgp::append_string(o, zv1);
            o = msgp::wrap(zv2.marshal_msg(o), &[])?;
        }
        o = msgp::append_string(o, "v");
        o = msgp::append_int(o, (*(&z.version)) as i64);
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
                "e" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_map_header_bytes(bts), &["Entries"])?;
                        bts = r;
                        let mut zv5 = std::mem::take(&mut z.entries);
                        zv5.clear();
                        for _ in 0..n {
                            let mut zv3 = msgp::KeyDefault::key_default(&zv5);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Entries"])?;
                            zv3 = v.into();
                            bts = r;
                            let mut zv4 = msgp::ValDefault::val_default(&zv5);
                            bts = msgp::wrap(zv4.unmarshal_msg(bts), &["Entries"])?;
                            zv5.insert(zv3, zv4);
                        }
                        z.entries = zv5;
                    }
                }
                "v" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bts), &["Version"])?;
                    z.version = v as _;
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

impl MRFReplicateEntry {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 3);
        o = msgp::append_string(o, "b");
        o = msgp::append_string(o, &z.bucket);
        o = msgp::append_string(o, "o");
        o = msgp::append_string(o, &z.object);
        o = msgp::append_string(o, "rc");
        o = msgp::append_int(o, (*(&z.retry_count)) as i64);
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
                "b" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Bucket"])?;
                    z.bucket = v.into();
                    bts = r;
                }
                "o" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Object"])?;
                    z.object = v.into();
                    bts = r;
                }
                "rc" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bts), &["RetryCount"])?;
                    z.retry_count = v as _;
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

impl ResyncStatusType {
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = b;
        o = msgp::append_int(o, (*(&self.0)) as i64);
        Ok(o)
    }

    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let mut bts = bts;
        let (v, r) = msgp::wrap(msgp::read_int_bytes(bts), &["ResyncStatusType"])?;
        self.0 = v as _;
        bts = r;
        Ok(bts)
    }
}

impl ResyncTarget {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 11);
        o = msgp::append_string(o, "Arn");
        o = msgp::append_string(o, &z.arn);
        o = msgp::append_string(o, "ResetID");
        o = msgp::append_string(o, &z.reset_id);
        o = msgp::append_string(o, "StartTime");
        o = msgp::append_go_time(o, (*(&z.start_time)).clone());
        o = msgp::append_string(o, "EndTime");
        o = msgp::append_go_time(o, (*(&z.end_time)).clone());
        o = msgp::append_string(o, "ResyncStatus");
        o = msgp::append_string(o, &z.resync_status);
        o = msgp::append_string(o, "ReplicatedSize");
        o = msgp::append_int64(o, (*(&z.replicated_size)) as i64);
        o = msgp::append_string(o, "FailedSize");
        o = msgp::append_int64(o, (*(&z.failed_size)) as i64);
        o = msgp::append_string(o, "FailedCount");
        o = msgp::append_int64(o, (*(&z.failed_count)) as i64);
        o = msgp::append_string(o, "ReplicatedCount");
        o = msgp::append_int64(o, (*(&z.replicated_count)) as i64);
        o = msgp::append_string(o, "Bucket");
        o = msgp::append_string(o, &z.bucket);
        o = msgp::append_string(o, "Object");
        o = msgp::append_string(o, &z.object);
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
                "Arn" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Arn"])?;
                    z.arn = v.into();
                    bts = r;
                }
                "ResetID" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["ResetID"])?;
                    z.reset_id = v.into();
                    bts = r;
                }
                "StartTime" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["StartTime"])?;
                    z.start_time = v;
                    bts = r;
                }
                "EndTime" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["EndTime"])?;
                    z.end_time = v;
                    bts = r;
                }
                "ResyncStatus" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["ResyncStatus"])?;
                    z.resync_status = v.into();
                    bts = r;
                }
                "ReplicatedSize" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["ReplicatedSize"])?;
                    z.replicated_size = v as _;
                    bts = r;
                }
                "FailedSize" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["FailedSize"])?;
                    z.failed_size = v as _;
                    bts = r;
                }
                "FailedCount" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["FailedCount"])?;
                    z.failed_count = v as _;
                    bts = r;
                }
                "ReplicatedCount" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["ReplicatedCount"])?;
                    z.replicated_count = v as _;
                    bts = r;
                }
                "Bucket" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Bucket"])?;
                    z.bucket = v.into();
                    bts = r;
                }
                "Object" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Object"])?;
                    z.object = v.into();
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

impl ResyncTargetsInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 1);
        o = msgp::append_string(o, "Targets");
        o = msgp::append_array_header(o, z.targets.len() as u32);
        for zv1 in z.targets.iter() {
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
                "Targets" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["Targets"])?;
                        bts = r;
                        let mut zv3 = std::mem::take(&mut z.targets);
                        zv3.clear();
                        for zv4 in 0..n {
                            let mut zv2 = msgp::vec_default(&zv3);
                            bts = msgp::wrap(zv2.unmarshal_msg(bts), &["Targets", &zv4.to_string()])?;
                            zv3.push(zv2);
                        }
                        z.targets = zv3;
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

impl TargetReplicationResyncStatus {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 11);
        o = msgp::append_string(o, "st");
        o = msgp::append_go_time(o, (*(&z.start_time)).clone());
        o = msgp::append_string(o, "lst");
        o = msgp::append_go_time(o, (*(&z.last_update)).clone());
        o = msgp::append_string(o, "id");
        o = msgp::append_string(o, &z.resync_id);
        o = msgp::append_string(o, "rdt");
        o = msgp::append_go_time(o, (*(&z.resync_before_date)).clone());
        o = msgp::append_string(o, "rst");
        o = msgp::wrap(z.resync_status.marshal_msg(o), &[])?;
        o = msgp::append_string(o, "fs");
        o = msgp::append_int64(o, (*(&z.failed_size)) as i64);
        o = msgp::append_string(o, "frc");
        o = msgp::append_int64(o, (*(&z.failed_count)) as i64);
        o = msgp::append_string(o, "rs");
        o = msgp::append_int64(o, (*(&z.replicated_size)) as i64);
        o = msgp::append_string(o, "rrc");
        o = msgp::append_int64(o, (*(&z.replicated_count)) as i64);
        o = msgp::append_string(o, "bkt");
        o = msgp::append_string(o, &z.bucket);
        o = msgp::append_string(o, "obj");
        o = msgp::append_string(o, &z.object);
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
                "lst" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["LastUpdate"])?;
                    z.last_update = v;
                    bts = r;
                }
                "id" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["ResyncID"])?;
                    z.resync_id = v.into();
                    bts = r;
                }
                "rdt" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["ResyncBeforeDate"])?;
                    z.resync_before_date = v;
                    bts = r;
                }
                "rst" => {
                    bts = msgp::wrap(z.resync_status.unmarshal_msg(bts), &["ResyncStatus"])?;
                }
                "fs" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["FailedSize"])?;
                    z.failed_size = v as _;
                    bts = r;
                }
                "frc" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["FailedCount"])?;
                    z.failed_count = v as _;
                    bts = r;
                }
                "rs" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["ReplicatedSize"])?;
                    z.replicated_size = v as _;
                    bts = r;
                }
                "rrc" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["ReplicatedCount"])?;
                    z.replicated_count = v as _;
                    bts = r;
                }
                "bkt" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Bucket"])?;
                    z.bucket = v.into();
                    bts = r;
                }
                "obj" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Object"])?;
                    z.object = v.into();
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

