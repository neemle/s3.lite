//! PORT OF go-src/cmd/bucket-replication-utils_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![warn(unused_must_use)] #![allow(unused_assignments)]
use super::*;
use crate::prelude::*;

impl BucketReplicationResyncStatus {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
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
                "brs" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_map_header_bytes(bytes), &["TargetsMap"])?;
                        bytes = r;
                        let mut zv5 = std::mem::take(&mut z.targets_map);
                        zv5.clear();
                        for _ in 0..n {
                            let mut zv3 = msgp::KeyDefault::key_default(&zv5);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["TargetsMap"])?;
                            zv3 = v.into();
                            bytes = r;
                            let mut zv4 = msgp::ValDefault::val_default(&zv5);
                            bytes = msgp::wrap(zv4.unmarshal_msg(bytes), &["TargetsMap"])?;
                            zv5.insert(zv3, zv4);
                        }
                        z.targets_map = zv5;
                    }
                }
                "id" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bytes), &["ID"])?;
                    z.id = v as _;
                    bytes = r;
                }
                "lu" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["LastUpdate"])?;
                    z.last_update = v;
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

impl MRFReplicateEntries {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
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
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "e" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_map_header_bytes(bytes), &["Entries"])?;
                        bytes = r;
                        let mut zv5 = std::mem::take(&mut z.entries);
                        zv5.clear();
                        for _ in 0..n {
                            let mut zv3 = msgp::KeyDefault::key_default(&zv5);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Entries"])?;
                            zv3 = v.into();
                            bytes = r;
                            let mut zv4 = msgp::ValDefault::val_default(&zv5);
                            bytes = msgp::wrap(zv4.unmarshal_msg(bytes), &["Entries"])?;
                            zv5.insert(zv3, zv4);
                        }
                        z.entries = zv5;
                    }
                }
                "v" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bytes), &["Version"])?;
                    z.version = v as _;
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

impl MRFReplicateEntry {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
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
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "b" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Bucket"])?;
                    z.bucket = v.into();
                    bytes = r;
                }
                "o" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Object"])?;
                    z.object = v.into();
                    bytes = r;
                }
                "rc" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bytes), &["RetryCount"])?;
                    z.retry_count = v as _;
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

impl ResyncStatusType {
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = bytes;
        o = msgp::append_int(o, (*(&self.0)) as i64);
        Ok(o)
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let mut bytes = bytes;
        let (v, r) = msgp::wrap(msgp::read_int_bytes(bytes), &["ResyncStatusType"])?;
        self.0 = v as _;
        bytes = r;
        Ok(bytes)
    }
}

impl ResyncTarget {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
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
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "Arn" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Arn"])?;
                    z.arn = v.into();
                    bytes = r;
                }
                "ResetID" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["ResetID"])?;
                    z.reset_id = v.into();
                    bytes = r;
                }
                "StartTime" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["StartTime"])?;
                    z.start_time = v;
                    bytes = r;
                }
                "EndTime" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["EndTime"])?;
                    z.end_time = v;
                    bytes = r;
                }
                "ResyncStatus" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["ResyncStatus"])?;
                    z.resync_status = v.into();
                    bytes = r;
                }
                "ReplicatedSize" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["ReplicatedSize"])?;
                    z.replicated_size = v as _;
                    bytes = r;
                }
                "FailedSize" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["FailedSize"])?;
                    z.failed_size = v as _;
                    bytes = r;
                }
                "FailedCount" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["FailedCount"])?;
                    z.failed_count = v as _;
                    bytes = r;
                }
                "ReplicatedCount" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["ReplicatedCount"])?;
                    z.replicated_count = v as _;
                    bytes = r;
                }
                "Bucket" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Bucket"])?;
                    z.bucket = v.into();
                    bytes = r;
                }
                "Object" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Object"])?;
                    z.object = v.into();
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

impl ResyncTargetsInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 1);
        o = msgp::append_string(o, "Targets");
        o = msgp::append_array_header(o, z.targets.len() as u32);
        for zv1 in z.targets.iter() {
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
                "Targets" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["Targets"])?;
                        bytes = r;
                        let mut zv3 = std::mem::take(&mut z.targets);
                        zv3.clear();
                        for zv4 in 0..n {
                            let mut zv2 = msgp::vec_default(&zv3);
                            bytes = msgp::wrap(zv2.unmarshal_msg(bytes), &["Targets", &zv4.to_string()])?;
                            zv3.push(zv2);
                        }
                        z.targets = zv3;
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

impl TargetReplicationResyncStatus {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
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
                "lst" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["LastUpdate"])?;
                    z.last_update = v;
                    bytes = r;
                }
                "id" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["ResyncID"])?;
                    z.resync_id = v.into();
                    bytes = r;
                }
                "rdt" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["ResyncBeforeDate"])?;
                    z.resync_before_date = v;
                    bytes = r;
                }
                "rst" => {
                    bytes = msgp::wrap(z.resync_status.unmarshal_msg(bytes), &["ResyncStatus"])?;
                }
                "fs" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["FailedSize"])?;
                    z.failed_size = v as _;
                    bytes = r;
                }
                "frc" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["FailedCount"])?;
                    z.failed_count = v as _;
                    bytes = r;
                }
                "rs" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["ReplicatedSize"])?;
                    z.replicated_size = v as _;
                    bytes = r;
                }
                "rrc" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["ReplicatedCount"])?;
                    z.replicated_count = v as _;
                    bytes = r;
                }
                "bkt" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Bucket"])?;
                    z.bucket = v.into();
                    bytes = r;
                }
                "obj" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Object"])?;
                    z.object = v.into();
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

