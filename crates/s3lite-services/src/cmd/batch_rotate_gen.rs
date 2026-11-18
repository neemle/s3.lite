//! PORT OF go-src/cmd/batch-rotate_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl BatchJobKeyRotateEncryption {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 3);
        o = msgp::append_string(o, "Type");
        o = msgp::wrap(z.type_.marshal_msg(o), &[])?;
        o = msgp::append_string(o, "Key");
        o = msgp::append_string(o, &z.key);
        o = msgp::append_string(o, "Context");
        o = msgp::append_string(o, &z.context);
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
                "Type" => {
                    bts = msgp::wrap(z.type_.unmarshal_msg(bts), &["Type"])?;
                }
                "Key" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Key"])?;
                    z.key = v.into();
                    bts = r;
                }
                "Context" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Context"])?;
                    z.context = v.into();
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

impl BatchJobKeyRotateFlags {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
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
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "Filter" => {
                    bts = msgp::wrap(z.filter.unmarshal_msg(bts), &["Filter"])?;
                }
                "Notify" => {
                    bts = msgp::wrap(z.notify.unmarshal_msg(bts), &["Notify"])?;
                }
                "Retry" => {
                    bts = msgp::wrap(z.retry.unmarshal_msg(bts), &["Retry"])?;
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl BatchJobKeyRotateV1 {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 5);
        o = msgp::append_string(o, "APIVersion");
        o = msgp::append_string(o, &z.api_version);
        o = msgp::append_string(o, "Flags");
        o = msgp::wrap(z.flags.marshal_msg(o), &[])?;
        o = msgp::append_string(o, "Bucket");
        o = msgp::append_string(o, &z.bucket);
        o = msgp::append_string(o, "Prefix");
        o = msgp::append_string(o, &z.prefix);
        o = msgp::append_string(o, "Encryption");
        o = msgp::wrap(z.encryption.marshal_msg(o), &[])?;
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
                "APIVersion" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["APIVersion"])?;
                    z.api_version = v.into();
                    bts = r;
                }
                "Flags" => {
                    bts = msgp::wrap(z.flags.unmarshal_msg(bts), &["Flags"])?;
                }
                "Bucket" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Bucket"])?;
                    z.bucket = v.into();
                    bts = r;
                }
                "Prefix" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Prefix"])?;
                    z.prefix = v.into();
                    bts = r;
                }
                "Encryption" => {
                    bts = msgp::wrap(z.encryption.unmarshal_msg(bts), &["Encryption"])?;
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl BatchKeyRotateFilter {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 7);
        o = msgp::append_string(o, "NewerThan");
        o = msgp::append_duration(o, *(&z.newer_than) as i64);
        o = msgp::append_string(o, "OlderThan");
        o = msgp::append_duration(o, *(&z.older_than) as i64);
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
        o = msgp::append_string(o, "KMSKeyID");
        o = msgp::append_string(o, &z.kms_key_id);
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
                "NewerThan" => {
                    let (v, r) = msgp::wrap(msgp::read_duration_bytes(bts), &["NewerThan"])?;
                    z.newer_than = v as _;
                    bts = r;
                }
                "OlderThan" => {
                    let (v, r) = msgp::wrap(msgp::read_duration_bytes(bts), &["OlderThan"])?;
                    z.older_than = v as _;
                    bts = r;
                }
                "CreatedAfter" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["CreatedAfter"])?;
                    z.created_after = v;
                    bts = r;
                }
                "CreatedBefore" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["CreatedBefore"])?;
                    z.created_before = v;
                    bts = r;
                }
                "Tags" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["Tags"])?;
                        bts = r;
                        let mut zv4 = std::mem::take(&mut z.tags);
                        zv4.clear();
                        for zv5 in 0..n {
                            let mut zv3 = msgp::vec_default(&zv4);
                            bts = msgp::wrap(zv3.unmarshal_msg(bts), &["Tags", &zv5.to_string()])?;
                            zv4.push(zv3);
                        }
                        z.tags = zv4;
                    }
                }
                "Metadata" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["Metadata"])?;
                        bts = r;
                        let mut zv7 = std::mem::take(&mut z.metadata);
                        zv7.clear();
                        for zv8 in 0..n {
                            let mut zv6 = msgp::vec_default(&zv7);
                            bts = msgp::wrap(zv6.unmarshal_msg(bts), &["Metadata", &zv8.to_string()])?;
                            zv7.push(zv6);
                        }
                        z.metadata = zv7;
                    }
                }
                "KMSKeyID" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["KMSKeyID"])?;
                    z.kms_key_id = v.into();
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

impl BatchKeyRotateNotification {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 2);
        o = msgp::append_string(o, "Endpoint");
        o = msgp::append_string(o, &z.endpoint);
        o = msgp::append_string(o, "Token");
        o = msgp::append_string(o, &z.token);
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
                "Endpoint" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Endpoint"])?;
                    z.endpoint = v.into();
                    bts = r;
                }
                "Token" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Token"])?;
                    z.token = v.into();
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

impl BatchKeyRotationType {
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = b;
        o = msgp::append_string(o, &self.0);
        Ok(o)
    }

    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let mut bts = bts;
        let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["BatchKeyRotationType"])?;
        self.0 = v.into();
        bts = r;
        Ok(bts)
    }
}

