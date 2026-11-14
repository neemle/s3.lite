//! PORT OF go-src/cmd/batch-rotate_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl BatchJobKeyRotateEncryption {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 3);
        o = msgp::AppendString(o, "Type");
        o = msgp::Wrap((&z.Type).MarshalMsg(o), &[])?;
        o = msgp::AppendString(o, "Key");
        o = msgp::AppendString(o, (&z.Key));
        o = msgp::AppendString(o, "Context");
        o = msgp::AppendString(o, (&z.Context));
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
                "Type" => {
                    bts = msgp::Wrap(z.Type.UnmarshalMsg(bts), &["Type"])?;
                }
                "Key" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Key"])?;
                    z.Key = v.into();
                    bts = r;
                }
                "Context" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Context"])?;
                    z.Context = v.into();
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

impl BatchJobKeyRotateFlags {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 3);
        o = msgp::AppendString(o, "Filter");
        o = msgp::Wrap((&z.Filter).MarshalMsg(o), &[])?;
        o = msgp::AppendString(o, "Notify");
        o = msgp::Wrap((&z.Notify).MarshalMsg(o), &[])?;
        o = msgp::AppendString(o, "Retry");
        o = msgp::Wrap((&z.Retry).MarshalMsg(o), &[])?;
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
                "Filter" => {
                    bts = msgp::Wrap(z.Filter.UnmarshalMsg(bts), &["Filter"])?;
                }
                "Notify" => {
                    bts = msgp::Wrap(z.Notify.UnmarshalMsg(bts), &["Notify"])?;
                }
                "Retry" => {
                    bts = msgp::Wrap(z.Retry.UnmarshalMsg(bts), &["Retry"])?;
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl BatchJobKeyRotateV1 {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 5);
        o = msgp::AppendString(o, "APIVersion");
        o = msgp::AppendString(o, (&z.APIVersion));
        o = msgp::AppendString(o, "Flags");
        o = msgp::Wrap((&z.Flags).MarshalMsg(o), &[])?;
        o = msgp::AppendString(o, "Bucket");
        o = msgp::AppendString(o, (&z.Bucket));
        o = msgp::AppendString(o, "Prefix");
        o = msgp::AppendString(o, (&z.Prefix));
        o = msgp::AppendString(o, "Encryption");
        o = msgp::Wrap((&z.Encryption).MarshalMsg(o), &[])?;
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
                "Flags" => {
                    bts = msgp::Wrap(z.Flags.UnmarshalMsg(bts), &["Flags"])?;
                }
                "Bucket" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Bucket"])?;
                    z.Bucket = v.into();
                    bts = r;
                }
                "Prefix" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Prefix"])?;
                    z.Prefix = v.into();
                    bts = r;
                }
                "Encryption" => {
                    bts = msgp::Wrap(z.Encryption.UnmarshalMsg(bts), &["Encryption"])?;
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl BatchKeyRotateFilter {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 7);
        o = msgp::AppendString(o, "NewerThan");
        o = msgp::AppendDuration(o, *(&z.NewerThan) as i64);
        o = msgp::AppendString(o, "OlderThan");
        o = msgp::AppendDuration(o, *(&z.OlderThan) as i64);
        o = msgp::AppendString(o, "CreatedAfter");
        o = msgp::AppendGoTime(o, (*(&z.CreatedAfter)).clone());
        o = msgp::AppendString(o, "CreatedBefore");
        o = msgp::AppendGoTime(o, (*(&z.CreatedBefore)).clone());
        o = msgp::AppendString(o, "Tags");
        o = msgp::AppendArrayHeader(o, (&z.Tags).len() as u32);
        for zv1 in (&z.Tags).iter() {
            o = msgp::Wrap(zv1.MarshalMsg(o), &[])?;
        }
        o = msgp::AppendString(o, "Metadata");
        o = msgp::AppendArrayHeader(o, (&z.Metadata).len() as u32);
        for zv2 in (&z.Metadata).iter() {
            o = msgp::Wrap(zv2.MarshalMsg(o), &[])?;
        }
        o = msgp::AppendString(o, "KMSKeyID");
        o = msgp::AppendString(o, (&z.KMSKeyID));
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
                "NewerThan" => {
                    let (v, r) = msgp::Wrap(msgp::ReadDurationBytes(bts), &["NewerThan"])?;
                    z.NewerThan = v as _;
                    bts = r;
                }
                "OlderThan" => {
                    let (v, r) = msgp::Wrap(msgp::ReadDurationBytes(bts), &["OlderThan"])?;
                    z.OlderThan = v as _;
                    bts = r;
                }
                "CreatedAfter" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["CreatedAfter"])?;
                    z.CreatedAfter = v;
                    bts = r;
                }
                "CreatedBefore" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["CreatedBefore"])?;
                    z.CreatedBefore = v;
                    bts = r;
                }
                "Tags" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["Tags"])?;
                        bts = r;
                        let mut zv4 = std::mem::take(&mut z.Tags);
                        zv4.clear();
                        for zv5 in 0..n {
                            let mut zv3 = msgp::vec_default(&zv4);
                            bts = msgp::Wrap(zv3.UnmarshalMsg(bts), &["Tags", &zv5.to_string()])?;
                            zv4.push(zv3);
                        }
                        z.Tags = zv4;
                    }
                }
                "Metadata" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["Metadata"])?;
                        bts = r;
                        let mut zv7 = std::mem::take(&mut z.Metadata);
                        zv7.clear();
                        for zv8 in 0..n {
                            let mut zv6 = msgp::vec_default(&zv7);
                            bts = msgp::Wrap(zv6.UnmarshalMsg(bts), &["Metadata", &zv8.to_string()])?;
                            zv7.push(zv6);
                        }
                        z.Metadata = zv7;
                    }
                }
                "KMSKeyID" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["KMSKeyID"])?;
                    z.KMSKeyID = v.into();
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

impl BatchKeyRotateNotification {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 2);
        o = msgp::AppendString(o, "Endpoint");
        o = msgp::AppendString(o, (&z.Endpoint));
        o = msgp::AppendString(o, "Token");
        o = msgp::AppendString(o, (&z.Token));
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
                "Endpoint" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Endpoint"])?;
                    z.Endpoint = v.into();
                    bts = r;
                }
                "Token" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Token"])?;
                    z.Token = v.into();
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

impl BatchKeyRotationType {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = b;
        o = msgp::AppendString(o, (&self.0));
        Ok(o)
    }

    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let mut bts = bts;
        let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["BatchKeyRotationType"])?;
        self.0 = v.into();
        bts = r;
        Ok(bts)
    }
}

