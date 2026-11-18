//! PORT OF go-src/cmd/batch-replicate_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl BatchJobReplicateCredentials {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 3);
        o = msgp::append_string(o, "AccessKey");
        o = msgp::append_string(o, &z.access_key);
        o = msgp::append_string(o, "SecretKey");
        o = msgp::append_string(o, &z.secret_key);
        o = msgp::append_string(o, "SessionToken");
        o = msgp::append_string(o, &z.session_token);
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
                "AccessKey" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["AccessKey"])?;
                    z.access_key = v.into();
                    bytes = r;
                }
                "SecretKey" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["SecretKey"])?;
                    z.secret_key = v.into();
                    bytes = r;
                }
                "SessionToken" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["SessionToken"])?;
                    z.session_token = v.into();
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

impl BatchJobReplicateFlags {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 3);
        o = msgp::append_string(o, "Filter");
        o = msgp::wrap(z.filter.marshal_msg(o), &[])?;
        o = msgp::append_string(o, "Notify");
        o = msgp::wrap(z.notify.marshal_msg(o), &[])?;
        o = msgp::append_string(o, "Retry");
        o = msgp::wrap(z.retry.marshal_msg(o), &[])?;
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
                "Filter" => {
                    bytes = msgp::wrap(z.filter.unmarshal_msg(bytes), &["Filter"])?;
                }
                "Notify" => {
                    bytes = msgp::wrap(z.notify.unmarshal_msg(bytes), &["Notify"])?;
                }
                "Retry" => {
                    bytes = msgp::wrap(z.retry.unmarshal_msg(bytes), &["Retry"])?;
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

impl BatchJobReplicateResourceType {
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = bytes;
        o = msgp::append_string(o, &self.0);
        Ok(o)
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let mut bytes = bytes;
        let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["BatchJobReplicateResourceType"])?;
        self.0 = v.into();
        bytes = r;
        Ok(bytes)
    }
}

impl BatchJobReplicateSource {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 7);
        o = msgp::append_string(o, "Type");
        o = msgp::wrap(z.type_.marshal_msg(o), &[])?;
        o = msgp::append_string(o, "Bucket");
        o = msgp::append_string(o, &z.bucket);
        o = msgp::append_string(o, "Prefix");
        o = msgp::wrap(z.prefix.marshal_msg(o), &[])?;
        o = msgp::append_string(o, "Endpoint");
        o = msgp::append_string(o, &z.endpoint);
        o = msgp::append_string(o, "Path");
        o = msgp::append_string(o, &z.path);
        o = msgp::append_string(o, "Creds");
        o = msgp::wrap(z.creds.marshal_msg(o), &[])?;
        o = msgp::append_string(o, "Snowball");
        o = msgp::wrap(z.snowball.marshal_msg(o), &[])?;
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
                "Type" => {
                    bytes = msgp::wrap(z.type_.unmarshal_msg(bytes), &["Type"])?;
                }
                "Bucket" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Bucket"])?;
                    z.bucket = v.into();
                    bytes = r;
                }
                "Prefix" => {
                    bytes = msgp::wrap(z.prefix.unmarshal_msg(bytes), &["Prefix"])?;
                }
                "Endpoint" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Endpoint"])?;
                    z.endpoint = v.into();
                    bytes = r;
                }
                "Path" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Path"])?;
                    z.path = v.into();
                    bytes = r;
                }
                "Creds" => {
                    bytes = msgp::wrap(z.creds.unmarshal_msg(bytes), &["Creds"])?;
                }
                "Snowball" => {
                    bytes = msgp::wrap(z.snowball.unmarshal_msg(bytes), &["Snowball"])?;
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

impl BatchJobReplicateTarget {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 6);
        o = msgp::append_string(o, "Type");
        o = msgp::wrap(z.type_.marshal_msg(o), &[])?;
        o = msgp::append_string(o, "Bucket");
        o = msgp::append_string(o, &z.bucket);
        o = msgp::append_string(o, "Prefix");
        o = msgp::append_string(o, &z.prefix);
        o = msgp::append_string(o, "Endpoint");
        o = msgp::append_string(o, &z.endpoint);
        o = msgp::append_string(o, "Path");
        o = msgp::append_string(o, &z.path);
        o = msgp::append_string(o, "Creds");
        o = msgp::wrap(z.creds.marshal_msg(o), &[])?;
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
                "Type" => {
                    bytes = msgp::wrap(z.type_.unmarshal_msg(bytes), &["Type"])?;
                }
                "Bucket" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Bucket"])?;
                    z.bucket = v.into();
                    bytes = r;
                }
                "Prefix" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Prefix"])?;
                    z.prefix = v.into();
                    bytes = r;
                }
                "Endpoint" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Endpoint"])?;
                    z.endpoint = v.into();
                    bytes = r;
                }
                "Path" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Path"])?;
                    z.path = v.into();
                    bytes = r;
                }
                "Creds" => {
                    bytes = msgp::wrap(z.creds.unmarshal_msg(bytes), &["Creds"])?;
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

impl BatchJobReplicateV1 {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 4);
        o = msgp::append_string(o, "APIVersion");
        o = msgp::append_string(o, &z.api_version);
        o = msgp::append_string(o, "Flags");
        o = msgp::wrap(z.flags.marshal_msg(o), &[])?;
        o = msgp::append_string(o, "Target");
        o = msgp::wrap(z.target.marshal_msg(o), &[])?;
        o = msgp::append_string(o, "Source");
        o = msgp::wrap(z.source.marshal_msg(o), &[])?;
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
                "APIVersion" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["APIVersion"])?;
                    z.api_version = v.into();
                    bytes = r;
                }
                "Flags" => {
                    bytes = msgp::wrap(z.flags.unmarshal_msg(bytes), &["Flags"])?;
                }
                "Target" => {
                    bytes = msgp::wrap(z.target.unmarshal_msg(bytes), &["Target"])?;
                }
                "Source" => {
                    bytes = msgp::wrap(z.source.unmarshal_msg(bytes), &["Source"])?;
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

impl BatchReplicateFilter {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 6);
        o = msgp::append_string(o, "NewerThan");
        o = msgp::append_duration(o, (&z.newer_than).0.as_nanos() as i64);
        o = msgp::append_string(o, "OlderThan");
        o = msgp::append_duration(o, (&z.older_than).0.as_nanos() as i64);
        o = msgp::append_string(o, "CreatedAfter");
        o = msgp::append_go_time(o, (*(&z.created_after)).clone());
        o = msgp::append_string(o, "CreatedBefore");
        o = msgp::append_go_time(o, (*(&z.created_before)).clone());
        o = msgp::append_string(o, "Tags");
        o = msgp::append_array_header(o, z.tags.len() as u32);
        for zv1 in z.tags.iter() {
            o = msgp::wrap(zv1.marshal_msg(o), &[])?;
        }
        o = msgp::append_string(o, "Metadata");
        o = msgp::append_array_header(o, z.metadata.len() as u32);
        for zv2 in z.metadata.iter() {
            o = msgp::wrap(zv2.marshal_msg(o), &[])?;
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
                "NewerThan" => {
                    let (v, r) = msgp::wrap(msgp::read_duration_bytes(bytes), &["NewerThan"])?;
                    z.newer_than.0 = std::time::Duration::from_nanos(v.max(0) as u64);
                    bytes = r;
                }
                "OlderThan" => {
                    let (v, r) = msgp::wrap(msgp::read_duration_bytes(bytes), &["OlderThan"])?;
                    z.older_than.0 = std::time::Duration::from_nanos(v.max(0) as u64);
                    bytes = r;
                }
                "CreatedAfter" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["CreatedAfter"])?;
                    z.created_after = v;
                    bytes = r;
                }
                "CreatedBefore" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["CreatedBefore"])?;
                    z.created_before = v;
                    bytes = r;
                }
                "Tags" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["Tags"])?;
                        bytes = r;
                        let mut zv4 = std::mem::take(&mut z.tags);
                        zv4.clear();
                        for zv5 in 0..n {
                            let mut zv3 = msgp::vec_default(&zv4);
                            bytes = msgp::wrap(zv3.unmarshal_msg(bytes), &["Tags", &zv5.to_string()])?;
                            zv4.push(zv3);
                        }
                        z.tags = zv4;
                    }
                }
                "Metadata" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["Metadata"])?;
                        bytes = r;
                        let mut zv7 = std::mem::take(&mut z.metadata);
                        zv7.clear();
                        for zv8 in 0..n {
                            let mut zv6 = msgp::vec_default(&zv7);
                            bytes = msgp::wrap(zv6.unmarshal_msg(bytes), &["Metadata", &zv8.to_string()])?;
                            zv7.push(zv6);
                        }
                        z.metadata = zv7;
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

