//! PORT OF go-src/cmd/bucket-replication-utils_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![warn(unused_must_use)] #![allow(unused_assignments)]
use super::*;
use crate::prelude::*;

impl BucketReplicationResyncStatus {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut output = bytes;
        output = msgp::append_map_header(output, 4);
        output = msgp::append_string(output, "v");
        output = msgp::append_int(output, (*(&z.version)) as i64);
        output = msgp::append_string(output, "brs");
        output = msgp::append_map_header(output, z.targets_map.len() as u32);
        for (zv1, zv2) in z.targets_map.iter() {
            output = msgp::append_string(output, zv1);
            output = msgp::wrap(zv2.marshal_msg(output), &[])?;
        }
        output = msgp::append_string(output, "id");
        output = msgp::append_int(output, (*(&z.id)) as i64);
        output = msgp::append_string(output, "lu");
        output = msgp::append_go_time(output, (*(&z.last_update)).clone());
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let (mut zb0001, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = self.unmarshal_field(msgp::unsafe_string(field), rest)?;
        }
        Ok(bytes)
    }

    /// Reads the value of a field of the map.
    fn unmarshal_field<'a>(&mut self, field: &str, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        match field {
            "v" => {
                let (value, rest) = msgp::wrap(msgp::read_int_bytes(bytes), &["Version"])?;
                z.version = value as _;
                Ok(rest)
            }
            "brs" => {
                z.unmarshal_targets_map(bytes)
            }
            "id" => {
                let (value, rest) = msgp::wrap(msgp::read_int_bytes(bytes), &["ID"])?;
                z.id = value as _;
                Ok(rest)
            }
            "lu" => {
                let (value, rest) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["LastUpdate"])?;
                z.last_update = value;
                Ok(rest)
            }
            _ => msgp::wrap(msgp::skip(bytes), &[]),
        }
    }

    /// Reads the "brs" field.
    fn unmarshal_targets_map<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (n, rest) = msgp::wrap(msgp::read_map_header_bytes(bytes), &["TargetsMap"])?;
        let mut bytes = rest;
        let mut zv5 = std::mem::take(&mut z.targets_map);
        zv5.clear();
        for _ in 0..n {
            let mut zv3 = msgp::KeyDefault::key_default(&zv5);
            let (value, rest) = msgp::wrap(msgp::read_string_bytes(bytes), &["TargetsMap"])?;
            zv3 = value.into();
            bytes = rest;
            let mut zv4 = msgp::ValDefault::val_default(&zv5);
            bytes = msgp::wrap(zv4.unmarshal_msg(bytes), &["TargetsMap"])?;
            zv5.insert(zv3, zv4);
        }
        z.targets_map = zv5;
        Ok(bytes)
    }
}

impl MRFReplicateEntries {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut output = bytes;
        output = msgp::append_map_header(output, 2);
        output = msgp::append_string(output, "e");
        output = msgp::append_map_header(output, z.entries.len() as u32);
        for (zv1, zv2) in z.entries.iter() {
            output = msgp::append_string(output, zv1);
            output = msgp::wrap(zv2.marshal_msg(output), &[])?;
        }
        output = msgp::append_string(output, "v");
        output = msgp::append_int(output, (*(&z.version)) as i64);
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let (mut zb0001, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = self.unmarshal_field(msgp::unsafe_string(field), rest)?;
        }
        Ok(bytes)
    }

    /// Reads the value of a field of the map.
    fn unmarshal_field<'a>(&mut self, field: &str, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        match field {
            "e" => {
                z.unmarshal_entries(bytes)
            }
            "v" => {
                let (value, rest) = msgp::wrap(msgp::read_int_bytes(bytes), &["Version"])?;
                z.version = value as _;
                Ok(rest)
            }
            _ => msgp::wrap(msgp::skip(bytes), &[]),
        }
    }

    /// Reads the "e" field.
    fn unmarshal_entries<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (n, rest) = msgp::wrap(msgp::read_map_header_bytes(bytes), &["Entries"])?;
        let mut bytes = rest;
        let mut zv5 = std::mem::take(&mut z.entries);
        zv5.clear();
        for _ in 0..n {
            let mut zv3 = msgp::KeyDefault::key_default(&zv5);
            let (value, rest) = msgp::wrap(msgp::read_string_bytes(bytes), &["Entries"])?;
            zv3 = value.into();
            bytes = rest;
            let mut zv4 = msgp::ValDefault::val_default(&zv5);
            bytes = msgp::wrap(zv4.unmarshal_msg(bytes), &["Entries"])?;
            zv5.insert(zv3, zv4);
        }
        z.entries = zv5;
        Ok(bytes)
    }
}

impl MRFReplicateEntry {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut output = bytes;
        output = msgp::append_map_header(output, 3);
        output = msgp::append_string(output, "b");
        output = msgp::append_string(output, &z.bucket);
        output = msgp::append_string(output, "o");
        output = msgp::append_string(output, &z.object);
        output = msgp::append_string(output, "rc");
        output = msgp::append_int(output, (*(&z.retry_count)) as i64);
        Ok(output)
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
                    let (value, rest) = msgp::wrap(msgp::read_string_bytes(bytes), &["Bucket"])?;
                    z.bucket = value.into();
                    bytes = rest;
                }
                "o" => {
                    let (value, rest) = msgp::wrap(msgp::read_string_bytes(bytes), &["Object"])?;
                    z.object = value.into();
                    bytes = rest;
                }
                "rc" => {
                    let (value, rest) = msgp::wrap(msgp::read_int_bytes(bytes), &["RetryCount"])?;
                    z.retry_count = value as _;
                    bytes = rest;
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
        let mut output = bytes;
        output = msgp::append_int(output, (*(&self.0)) as i64);
        Ok(output)
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let mut bytes = bytes;
        let (value, rest) = msgp::wrap(msgp::read_int_bytes(bytes), &["ResyncStatusType"])?;
        self.0 = value as _;
        bytes = rest;
        Ok(bytes)
    }
}

impl ResyncTarget {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut output = bytes;
        output = msgp::append_map_header(output, 11);
        output = msgp::append_string(output, "Arn");
        output = msgp::append_string(output, &z.arn);
        output = msgp::append_string(output, "ResetID");
        output = msgp::append_string(output, &z.reset_id);
        output = msgp::append_string(output, "StartTime");
        output = msgp::append_go_time(output, (*(&z.start_time)).clone());
        output = msgp::append_string(output, "EndTime");
        output = msgp::append_go_time(output, (*(&z.end_time)).clone());
        output = msgp::append_string(output, "ResyncStatus");
        output = msgp::append_string(output, &z.resync_status);
        output = msgp::append_string(output, "ReplicatedSize");
        output = msgp::append_int64(output, (*(&z.replicated_size)) as i64);
        output = msgp::append_string(output, "FailedSize");
        output = msgp::append_int64(output, (*(&z.failed_size)) as i64);
        output = msgp::append_string(output, "FailedCount");
        output = msgp::append_int64(output, (*(&z.failed_count)) as i64);
        output = msgp::append_string(output, "ReplicatedCount");
        output = msgp::append_int64(output, (*(&z.replicated_count)) as i64);
        output = msgp::append_string(output, "Bucket");
        output = msgp::append_string(output, &z.bucket);
        output = msgp::append_string(output, "Object");
        output = msgp::append_string(output, &z.object);
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let (mut zb0001, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = self.unmarshal_field(msgp::unsafe_string(field), rest)?;
        }
        Ok(bytes)
    }

    /// Reads the value of a field of the map.
    fn unmarshal_field<'a>(&mut self, field: &str, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        match field {
            "Arn" => {
                let (value, rest) = msgp::wrap(msgp::read_string_bytes(bytes), &["Arn"])?;
                z.arn = value.into();
                Ok(rest)
            }
            "ResetID" => {
                let (value, rest) = msgp::wrap(msgp::read_string_bytes(bytes), &["ResetID"])?;
                z.reset_id = value.into();
                Ok(rest)
            }
            "StartTime" => {
                let (value, rest) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["StartTime"])?;
                z.start_time = value;
                Ok(rest)
            }
            "EndTime" => {
                let (value, rest) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["EndTime"])?;
                z.end_time = value;
                Ok(rest)
            }
            _ => z.unmarshal_more_fields(field, bytes),
        }
    }

    /// Reads the value of a field of the map (continued).
    fn unmarshal_more_fields<'a>(&mut self, field: &str, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        match field {
            "ResyncStatus" => {
                let (value, rest) = msgp::wrap(msgp::read_string_bytes(bytes), &["ResyncStatus"])?;
                z.resync_status = value.into();
                Ok(rest)
            }
            "ReplicatedSize" => {
                let (value, rest) = msgp::wrap(msgp::read_int64_bytes(bytes), &["ReplicatedSize"])?;
                z.replicated_size = value as _;
                Ok(rest)
            }
            "FailedSize" => {
                let (value, rest) = msgp::wrap(msgp::read_int64_bytes(bytes), &["FailedSize"])?;
                z.failed_size = value as _;
                Ok(rest)
            }
            "FailedCount" => {
                let (value, rest) = msgp::wrap(msgp::read_int64_bytes(bytes), &["FailedCount"])?;
                z.failed_count = value as _;
                Ok(rest)
            }
            _ => z.unmarshal_remaining_fields(field, bytes),
        }
    }

    /// Reads the value of a field of the map (continued).
    fn unmarshal_remaining_fields<'a>(&mut self, field: &str, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        match field {
            "ReplicatedCount" => {
                let (value, rest) = msgp::wrap(msgp::read_int64_bytes(bytes), &["ReplicatedCount"])?;
                z.replicated_count = value as _;
                Ok(rest)
            }
            "Bucket" => {
                let (value, rest) = msgp::wrap(msgp::read_string_bytes(bytes), &["Bucket"])?;
                z.bucket = value.into();
                Ok(rest)
            }
            "Object" => {
                let (value, rest) = msgp::wrap(msgp::read_string_bytes(bytes), &["Object"])?;
                z.object = value.into();
                Ok(rest)
            }
            _ => msgp::wrap(msgp::skip(bytes), &[]),
        }
    }
}

impl ResyncTargetsInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut output = bytes;
        output = msgp::append_map_header(output, 1);
        output = msgp::append_string(output, "Targets");
        output = msgp::append_array_header(output, z.targets.len() as u32);
        for zv1 in z.targets.iter() {
            output = msgp::wrap(zv1.marshal_msg(output), &[])?;
        }
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let (mut zb0001, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = self.unmarshal_field(msgp::unsafe_string(field), rest)?;
        }
        Ok(bytes)
    }

    /// Reads the value of a field of the map.
    fn unmarshal_field<'a>(&mut self, field: &str, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        match field {
            "Targets" => {
                z.unmarshal_targets(bytes)
            }
            _ => msgp::wrap(msgp::skip(bytes), &[]),
        }
    }

    /// Reads the "Targets" field.
    fn unmarshal_targets<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (n, rest) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["Targets"])?;
        let mut bytes = rest;
        let mut zv3 = std::mem::take(&mut z.targets);
        zv3.clear();
        for zv4 in 0..n {
            let mut zv2 = msgp::vec_default(&zv3);
            bytes = msgp::wrap(zv2.unmarshal_msg(bytes), &["Targets", &zv4.to_string()])?;
            zv3.push(zv2);
        }
        z.targets = zv3;
        Ok(bytes)
    }
}

impl TargetReplicationResyncStatus {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut output = bytes;
        output = msgp::append_map_header(output, 11);
        output = msgp::append_string(output, "st");
        output = msgp::append_go_time(output, (*(&z.start_time)).clone());
        output = msgp::append_string(output, "lst");
        output = msgp::append_go_time(output, (*(&z.last_update)).clone());
        output = msgp::append_string(output, "id");
        output = msgp::append_string(output, &z.resync_id);
        output = msgp::append_string(output, "rdt");
        output = msgp::append_go_time(output, (*(&z.resync_before_date)).clone());
        output = msgp::append_string(output, "rst");
        output = msgp::wrap(z.resync_status.marshal_msg(output), &[])?;
        output = msgp::append_string(output, "fs");
        output = msgp::append_int64(output, (*(&z.failed_size)) as i64);
        output = msgp::append_string(output, "frc");
        output = msgp::append_int64(output, (*(&z.failed_count)) as i64);
        output = msgp::append_string(output, "rs");
        output = msgp::append_int64(output, (*(&z.replicated_size)) as i64);
        output = msgp::append_string(output, "rrc");
        output = msgp::append_int64(output, (*(&z.replicated_count)) as i64);
        output = msgp::append_string(output, "bkt");
        output = msgp::append_string(output, &z.bucket);
        output = msgp::append_string(output, "obj");
        output = msgp::append_string(output, &z.object);
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let (mut zb0001, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = self.unmarshal_field(msgp::unsafe_string(field), rest)?;
        }
        Ok(bytes)
    }

    /// Reads the value of a field of the map.
    fn unmarshal_field<'a>(&mut self, field: &str, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        match field {
            "st" => {
                let (value, rest) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["StartTime"])?;
                z.start_time = value;
                Ok(rest)
            }
            "lst" => {
                let (value, rest) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["LastUpdate"])?;
                z.last_update = value;
                Ok(rest)
            }
            "id" => {
                let (value, rest) = msgp::wrap(msgp::read_string_bytes(bytes), &["ResyncID"])?;
                z.resync_id = value.into();
                Ok(rest)
            }
            "rdt" => {
                let (value, rest) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["ResyncBeforeDate"])?;
                z.resync_before_date = value;
                Ok(rest)
            }
            _ => z.unmarshal_more_fields(field, bytes),
        }
    }

    /// Reads the value of a field of the map (continued).
    fn unmarshal_more_fields<'a>(&mut self, field: &str, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        match field {
            "rst" => {
                msgp::wrap(z.resync_status.unmarshal_msg(bytes), &["ResyncStatus"])
            }
            "fs" => {
                let (value, rest) = msgp::wrap(msgp::read_int64_bytes(bytes), &["FailedSize"])?;
                z.failed_size = value as _;
                Ok(rest)
            }
            "frc" => {
                let (value, rest) = msgp::wrap(msgp::read_int64_bytes(bytes), &["FailedCount"])?;
                z.failed_count = value as _;
                Ok(rest)
            }
            "rs" => {
                let (value, rest) = msgp::wrap(msgp::read_int64_bytes(bytes), &["ReplicatedSize"])?;
                z.replicated_size = value as _;
                Ok(rest)
            }
            _ => z.unmarshal_remaining_fields(field, bytes),
        }
    }

    /// Reads the value of a field of the map (continued).
    fn unmarshal_remaining_fields<'a>(&mut self, field: &str, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        match field {
            "rrc" => {
                let (value, rest) = msgp::wrap(msgp::read_int64_bytes(bytes), &["ReplicatedCount"])?;
                z.replicated_count = value as _;
                Ok(rest)
            }
            "bkt" => {
                let (value, rest) = msgp::wrap(msgp::read_string_bytes(bytes), &["Bucket"])?;
                z.bucket = value.into();
                Ok(rest)
            }
            "obj" => {
                let (value, rest) = msgp::wrap(msgp::read_string_bytes(bytes), &["Object"])?;
                z.object = value.into();
                Ok(rest)
            }
            _ => msgp::wrap(msgp::skip(bytes), &[]),
        }
    }
}

#[cfg(test)]
mod tests;
