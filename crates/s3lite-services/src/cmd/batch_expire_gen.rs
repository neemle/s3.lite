//! PORT OF go-src/cmd/batch-expire_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl BatchJobExpire {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 6);
        o = msgp::AppendString(o, "APIVersion");
        o = msgp::AppendString(o, (&z.APIVersion));
        o = msgp::AppendString(o, "Bucket");
        o = msgp::AppendString(o, (&z.Bucket));
        o = msgp::AppendString(o, "Prefix");
        o = msgp::Wrap((&z.Prefix).MarshalMsg(o), &[])?;
        o = msgp::AppendString(o, "NotificationCfg");
        o = msgp::Wrap((&z.NotificationCfg).MarshalMsg(o), &[])?;
        o = msgp::AppendString(o, "Retry");
        o = msgp::Wrap((&z.Retry).MarshalMsg(o), &[])?;
        o = msgp::AppendString(o, "Rules");
        o = msgp::AppendArrayHeader(o, (&z.Rules).len() as u32);
        for zv1 in (&z.Rules).iter() {
            o = msgp::Wrap(zv1.MarshalMsg(o), &[])?;
        }
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "APIVersion" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["APIVersion"])?;
                    z.APIVersion = v.into();
                    bts = r;
                }
                "Bucket" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Bucket"])?;
                    z.Bucket = v.into();
                    bts = r;
                }
                "Prefix" => {
                    bts = msgp::Wrap(z.Prefix.UnmarshalMsg(bts), &["Prefix"])?;
                }
                "NotificationCfg" => {
                    bts = msgp::Wrap(z.NotificationCfg.UnmarshalMsg(bts), &["NotificationCfg"])?;
                }
                "Retry" => {
                    bts = msgp::Wrap(z.Retry.UnmarshalMsg(bts), &["Retry"])?;
                }
                "Rules" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["Rules"])?;
                        bts = r;
                        let mut zv3 = std::mem::take(&mut z.Rules);
                        zv3.clear();
                        for zv4 in 0..n {
                            let mut zv2 = msgp::vec_default(&zv3);
                            bts = msgp::Wrap(zv2.UnmarshalMsg(bts), &["Rules", &zv4.to_string()])?;
                            zv3.push(zv2);
                        }
                        z.Rules = zv3;
                    }
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl BatchJobExpireFilter {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 8);
        o = msgp::AppendString(o, "OlderThan");
        o = msgp::AppendDuration(o, (*(&z.OlderThan)).0.as_nanos() as i64);
        o = msgp::AppendString(o, "CreatedBefore");
        match (&z.CreatedBefore).as_ref() {
            None => { o = msgp::AppendNil(o); }
            Some(zv1) => {
            o = msgp::AppendGoTime(o, (*zv1).clone());
            }
        }
        o = msgp::AppendString(o, "Tags");
        o = msgp::AppendArrayHeader(o, (&z.Tags).len() as u32);
        for zv2 in (&z.Tags).iter() {
            o = msgp::Wrap(zv2.MarshalMsg(o), &[])?;
        }
        o = msgp::AppendString(o, "Metadata");
        o = msgp::AppendArrayHeader(o, (&z.Metadata).len() as u32);
        for zv3 in (&z.Metadata).iter() {
            o = msgp::Wrap(zv3.MarshalMsg(o), &[])?;
        }
        o = msgp::AppendString(o, "Size");
        o = msgp::Wrap((&z.Size).MarshalMsg(o), &[])?;
        o = msgp::AppendString(o, "Type");
        o = msgp::AppendString(o, (&z.Type));
        o = msgp::AppendString(o, "Name");
        o = msgp::AppendString(o, (&z.Name));
        o = msgp::AppendString(o, "Purge");
        o = msgp::Wrap((&z.Purge).MarshalMsg(o), &[])?;
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "OlderThan" => {
                    let (v, r) = msgp::Wrap(msgp::ReadDurationBytes(bts), &["OlderThan"])?;
                    z.OlderThan.0 = std::time::Duration::from_nanos(v.max(0) as u64);
                    bts = r;
                }
                "CreatedBefore" => {
                    if msgp::IsNil(bts) {
                        bts = msgp::ReadNilBytes(bts)?;
                        z.CreatedBefore = None;
                    } else {
                        let mut zv4 = msgp::opt_default(&z.CreatedBefore);
                        let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["CreatedBefore"])?;
                        zv4 = v;
                        bts = r;
                        z.CreatedBefore = Some(zv4);
                    }
                }
                "Tags" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["Tags"])?;
                        bts = r;
                        let mut zv6 = std::mem::take(&mut z.Tags);
                        zv6.clear();
                        for zv7 in 0..n {
                            let mut zv5 = msgp::vec_default(&zv6);
                            bts = msgp::Wrap(zv5.UnmarshalMsg(bts), &["Tags", &zv7.to_string()])?;
                            zv6.push(zv5);
                        }
                        z.Tags = zv6;
                    }
                }
                "Metadata" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["Metadata"])?;
                        bts = r;
                        let mut zv9 = std::mem::take(&mut z.Metadata);
                        zv9.clear();
                        for zv10 in 0..n {
                            let mut zv8 = msgp::vec_default(&zv9);
                            bts = msgp::Wrap(zv8.UnmarshalMsg(bts), &["Metadata", &zv10.to_string()])?;
                            zv9.push(zv8);
                        }
                        z.Metadata = zv9;
                    }
                }
                "Size" => {
                    bts = msgp::Wrap(z.Size.UnmarshalMsg(bts), &["Size"])?;
                }
                "Type" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Type"])?;
                    z.Type = v.into();
                    bts = r;
                }
                "Name" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Name"])?;
                    z.Name = v.into();
                    bts = r;
                }
                "Purge" => {
                    bts = msgp::Wrap(z.Purge.UnmarshalMsg(bts), &["Purge"])?;
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl BatchJobExpirePurge {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 1);
        o = msgp::AppendString(o, "RetainVersions");
        o = msgp::AppendInt(o, (*(&z.RetainVersions)) as i64);
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "RetainVersions" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["RetainVersions"])?;
                    z.RetainVersions = v as _;
                    bts = r;
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

