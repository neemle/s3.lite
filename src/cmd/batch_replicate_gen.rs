//! PORT OF go-src/cmd/batch-replicate_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl BatchJobReplicateCredentials {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 3);
        o = msgp::AppendString(o, "AccessKey");
        o = msgp::AppendString(o, (&z.AccessKey));
        o = msgp::AppendString(o, "SecretKey");
        o = msgp::AppendString(o, (&z.SecretKey));
        o = msgp::AppendString(o, "SessionToken");
        o = msgp::AppendString(o, (&z.SessionToken));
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
                "AccessKey" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["AccessKey"])?;
                    z.AccessKey = v.into();
                    bts = r;
                }
                "SecretKey" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["SecretKey"])?;
                    z.SecretKey = v.into();
                    bts = r;
                }
                "SessionToken" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["SessionToken"])?;
                    z.SessionToken = v.into();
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

impl BatchJobReplicateFlags {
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

impl BatchJobReplicateResourceType {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = b;
        o = msgp::AppendString(o, (&self.0));
        Ok(o)
    }

    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let mut bts = bts;
        let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["BatchJobReplicateResourceType"])?;
        self.0 = v.into();
        bts = r;
        Ok(bts)
    }
}

impl BatchJobReplicateSource {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 7);
        o = msgp::AppendString(o, "Type");
        o = msgp::Wrap((&z.Type).MarshalMsg(o), &[])?;
        o = msgp::AppendString(o, "Bucket");
        o = msgp::AppendString(o, (&z.Bucket));
        o = msgp::AppendString(o, "Prefix");
        o = msgp::Wrap((&z.Prefix).MarshalMsg(o), &[])?;
        o = msgp::AppendString(o, "Endpoint");
        o = msgp::AppendString(o, (&z.Endpoint));
        o = msgp::AppendString(o, "Path");
        o = msgp::AppendString(o, (&z.Path));
        o = msgp::AppendString(o, "Creds");
        o = msgp::Wrap((&z.Creds).MarshalMsg(o), &[])?;
        o = msgp::AppendString(o, "Snowball");
        o = msgp::Wrap((&z.Snowball).MarshalMsg(o), &[])?;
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
                "Bucket" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Bucket"])?;
                    z.Bucket = v.into();
                    bts = r;
                }
                "Prefix" => {
                    bts = msgp::Wrap(z.Prefix.UnmarshalMsg(bts), &["Prefix"])?;
                }
                "Endpoint" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Endpoint"])?;
                    z.Endpoint = v.into();
                    bts = r;
                }
                "Path" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Path"])?;
                    z.Path = v.into();
                    bts = r;
                }
                "Creds" => {
                    bts = msgp::Wrap(z.Creds.UnmarshalMsg(bts), &["Creds"])?;
                }
                "Snowball" => {
                    bts = msgp::Wrap(z.Snowball.UnmarshalMsg(bts), &["Snowball"])?;
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl BatchJobReplicateTarget {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 6);
        o = msgp::AppendString(o, "Type");
        o = msgp::Wrap((&z.Type).MarshalMsg(o), &[])?;
        o = msgp::AppendString(o, "Bucket");
        o = msgp::AppendString(o, (&z.Bucket));
        o = msgp::AppendString(o, "Prefix");
        o = msgp::AppendString(o, (&z.Prefix));
        o = msgp::AppendString(o, "Endpoint");
        o = msgp::AppendString(o, (&z.Endpoint));
        o = msgp::AppendString(o, "Path");
        o = msgp::AppendString(o, (&z.Path));
        o = msgp::AppendString(o, "Creds");
        o = msgp::Wrap((&z.Creds).MarshalMsg(o), &[])?;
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
                "Endpoint" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Endpoint"])?;
                    z.Endpoint = v.into();
                    bts = r;
                }
                "Path" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Path"])?;
                    z.Path = v.into();
                    bts = r;
                }
                "Creds" => {
                    bts = msgp::Wrap(z.Creds.UnmarshalMsg(bts), &["Creds"])?;
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl BatchJobReplicateV1 {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 4);
        o = msgp::AppendString(o, "APIVersion");
        o = msgp::AppendString(o, (&z.APIVersion));
        o = msgp::AppendString(o, "Flags");
        o = msgp::Wrap((&z.Flags).MarshalMsg(o), &[])?;
        o = msgp::AppendString(o, "Target");
        o = msgp::Wrap((&z.Target).MarshalMsg(o), &[])?;
        o = msgp::AppendString(o, "Source");
        o = msgp::Wrap((&z.Source).MarshalMsg(o), &[])?;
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
                "Target" => {
                    bts = msgp::Wrap(z.Target.UnmarshalMsg(bts), &["Target"])?;
                }
                "Source" => {
                    bts = msgp::Wrap(z.Source.UnmarshalMsg(bts), &["Source"])?;
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl BatchReplicateFilter {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 6);
        o = msgp::AppendString(o, "NewerThan");
        o = msgp::AppendDuration(o, (*(&z.NewerThan)).0.as_nanos() as i64);
        o = msgp::AppendString(o, "OlderThan");
        o = msgp::AppendDuration(o, (*(&z.OlderThan)).0.as_nanos() as i64);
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
                    z.NewerThan.0 = std::time::Duration::from_nanos(v.max(0) as u64);
                    bts = r;
                }
                "OlderThan" => {
                    let (v, r) = msgp::Wrap(msgp::ReadDurationBytes(bts), &["OlderThan"])?;
                    z.OlderThan.0 = std::time::Duration::from_nanos(v.max(0) as u64);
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
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

