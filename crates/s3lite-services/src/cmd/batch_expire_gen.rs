//! PORT OF go-src/cmd/batch-expire_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![warn(unused_must_use)] #![allow(unused_assignments)]
use super::*;
use crate::prelude::*;

impl BatchJobExpire {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 6);
        o = msgp::append_string(o, "APIVersion");
        o = msgp::append_string(o, &z.api_version);
        o = msgp::append_string(o, "Bucket");
        o = msgp::append_string(o, &z.bucket);
        o = msgp::append_string(o, "Prefix");
        o = msgp::wrap(z.prefix.marshal_msg(o), &[])?;
        o = msgp::append_string(o, "NotificationCfg");
        o = msgp::wrap(z.notification_cfg.marshal_msg(o), &[])?;
        o = msgp::append_string(o, "Retry");
        o = msgp::wrap(z.retry.marshal_msg(o), &[])?;
        o = msgp::append_string(o, "Rules");
        o = msgp::append_array_header(o, z.rules.len() as u32);
        for zv1 in z.rules.iter() {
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
                "APIVersion" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["APIVersion"])?;
                    z.api_version = v.into();
                    bts = r;
                }
                "Bucket" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Bucket"])?;
                    z.bucket = v.into();
                    bts = r;
                }
                "Prefix" => {
                    bts = msgp::wrap(z.prefix.unmarshal_msg(bts), &["Prefix"])?;
                }
                "NotificationCfg" => {
                    bts = msgp::wrap(z.notification_cfg.unmarshal_msg(bts), &["NotificationCfg"])?;
                }
                "Retry" => {
                    bts = msgp::wrap(z.retry.unmarshal_msg(bts), &["Retry"])?;
                }
                "Rules" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["Rules"])?;
                        bts = r;
                        let mut zv3 = std::mem::take(&mut z.rules);
                        zv3.clear();
                        for zv4 in 0..n {
                            let mut zv2 = msgp::vec_default(&zv3);
                            bts = msgp::wrap(zv2.unmarshal_msg(bts), &["Rules", &zv4.to_string()])?;
                            zv3.push(zv2);
                        }
                        z.rules = zv3;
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

impl BatchJobExpireFilter {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 8);
        o = msgp::append_string(o, "OlderThan");
        o = msgp::append_duration(o, (&z.older_than).0.as_nanos() as i64);
        o = msgp::append_string(o, "CreatedBefore");
        match z.created_before.as_ref() {
            None => { o = msgp::append_nil(o); }
            Some(zv1) => {
            o = msgp::append_go_time(o, (*zv1).clone());
            }
        }
        o = msgp::append_string(o, "Tags");
        o = msgp::append_array_header(o, z.tags.len() as u32);
        for zv2 in z.tags.iter() {
            o = msgp::wrap(zv2.marshal_msg(o), &[])?;
        }
        o = msgp::append_string(o, "Metadata");
        o = msgp::append_array_header(o, z.metadata.len() as u32);
        for zv3 in z.metadata.iter() {
            o = msgp::wrap(zv3.marshal_msg(o), &[])?;
        }
        o = msgp::append_string(o, "Size");
        o = msgp::wrap(z.size.marshal_msg(o), &[])?;
        o = msgp::append_string(o, "Type");
        o = msgp::append_string(o, &z.type_);
        o = msgp::append_string(o, "Name");
        o = msgp::append_string(o, &z.name);
        o = msgp::append_string(o, "Purge");
        o = msgp::wrap(z.purge.marshal_msg(o), &[])?;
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
                "OlderThan" => {
                    let (v, r) = msgp::wrap(msgp::read_duration_bytes(bts), &["OlderThan"])?;
                    z.older_than.0 = std::time::Duration::from_nanos(v.max(0) as u64);
                    bts = r;
                }
                "CreatedBefore" => {
                    if msgp::is_nil(bts) {
                        bts = msgp::read_nil_bytes(bts)?;
                        z.created_before = None;
                    } else {
                        let mut zv4 = msgp::opt_default(&z.created_before);
                        let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["CreatedBefore"])?;
                        zv4 = v;
                        bts = r;
                        z.created_before = Some(zv4);
                    }
                }
                "Tags" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["Tags"])?;
                        bts = r;
                        let mut zv6 = std::mem::take(&mut z.tags);
                        zv6.clear();
                        for zv7 in 0..n {
                            let mut zv5 = msgp::vec_default(&zv6);
                            bts = msgp::wrap(zv5.unmarshal_msg(bts), &["Tags", &zv7.to_string()])?;
                            zv6.push(zv5);
                        }
                        z.tags = zv6;
                    }
                }
                "Metadata" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["Metadata"])?;
                        bts = r;
                        let mut zv9 = std::mem::take(&mut z.metadata);
                        zv9.clear();
                        for zv10 in 0..n {
                            let mut zv8 = msgp::vec_default(&zv9);
                            bts = msgp::wrap(zv8.unmarshal_msg(bts), &["Metadata", &zv10.to_string()])?;
                            zv9.push(zv8);
                        }
                        z.metadata = zv9;
                    }
                }
                "Size" => {
                    bts = msgp::wrap(z.size.unmarshal_msg(bts), &["Size"])?;
                }
                "Type" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Type"])?;
                    z.type_ = v.into();
                    bts = r;
                }
                "Name" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Name"])?;
                    z.name = v.into();
                    bts = r;
                }
                "Purge" => {
                    bts = msgp::wrap(z.purge.unmarshal_msg(bts), &["Purge"])?;
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl BatchJobExpirePurge {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 1);
        o = msgp::append_string(o, "RetainVersions");
        o = msgp::append_int(o, (*(&z.retain_versions)) as i64);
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
                "RetainVersions" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bts), &["RetainVersions"])?;
                    z.retain_versions = v as _;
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

