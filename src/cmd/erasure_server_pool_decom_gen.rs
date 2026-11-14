//! PORT OF go-src/cmd/erasure-server-pool-decom_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl PoolDecommissionInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 16);
        o = msgp::AppendString(o, "st");
        o = msgp::AppendGoTime(o, (*(&z.StartTime)).clone());
        o = msgp::AppendString(o, "ss");
        o = msgp::AppendInt64(o, (*(&z.StartSize)) as i64);
        o = msgp::AppendString(o, "ts");
        o = msgp::AppendInt64(o, (*(&z.TotalSize)) as i64);
        o = msgp::AppendString(o, "cs");
        o = msgp::AppendInt64(o, (*(&z.CurrentSize)) as i64);
        o = msgp::AppendString(o, "cmp");
        o = msgp::AppendBool(o, *(&z.Complete));
        o = msgp::AppendString(o, "fl");
        o = msgp::AppendBool(o, *(&z.Failed));
        o = msgp::AppendString(o, "cnl");
        o = msgp::AppendBool(o, *(&z.Canceled));
        o = msgp::AppendString(o, "bkts");
        o = msgp::AppendArrayHeader(o, (&z.QueuedBuckets).len() as u32);
        for zv1 in (&z.QueuedBuckets).iter() {
            o = msgp::AppendString(o, zv1);
        }
        o = msgp::AppendString(o, "dbkts");
        o = msgp::AppendArrayHeader(o, (&z.DecommissionedBuckets).len() as u32);
        for zv2 in (&z.DecommissionedBuckets).iter() {
            o = msgp::AppendString(o, zv2);
        }
        o = msgp::AppendString(o, "bkt");
        o = msgp::AppendString(o, (&z.Bucket));
        o = msgp::AppendString(o, "pfx");
        o = msgp::AppendString(o, (&z.Prefix));
        o = msgp::AppendString(o, "obj");
        o = msgp::AppendString(o, (&z.Object));
        o = msgp::AppendString(o, "id");
        o = msgp::AppendInt64(o, (*(&z.ItemsDecommissioned)) as i64);
        o = msgp::AppendString(o, "idf");
        o = msgp::AppendInt64(o, (*(&z.ItemsDecommissionFailed)) as i64);
        o = msgp::AppendString(o, "bd");
        o = msgp::AppendInt64(o, (*(&z.BytesDone)) as i64);
        o = msgp::AppendString(o, "bf");
        o = msgp::AppendInt64(o, (*(&z.BytesFailed)) as i64);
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
                "st" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["StartTime"])?;
                    z.StartTime = v;
                    bts = r;
                }
                "ss" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["StartSize"])?;
                    z.StartSize = v as _;
                    bts = r;
                }
                "ts" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["TotalSize"])?;
                    z.TotalSize = v as _;
                    bts = r;
                }
                "cs" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["CurrentSize"])?;
                    z.CurrentSize = v as _;
                    bts = r;
                }
                "cmp" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Complete"])?;
                    z.Complete = v;
                    bts = r;
                }
                "fl" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Failed"])?;
                    z.Failed = v;
                    bts = r;
                }
                "cnl" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Canceled"])?;
                    z.Canceled = v;
                    bts = r;
                }
                "bkts" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["QueuedBuckets"])?;
                        bts = r;
                        let mut zv4 = std::mem::take(&mut z.QueuedBuckets);
                        zv4.clear();
                        for zv5 in 0..n {
                            let mut zv3 = msgp::vec_default(&zv4);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["QueuedBuckets", &zv5.to_string()])?;
                            zv3 = v.into();
                            bts = r;
                            zv4.push(zv3);
                        }
                        z.QueuedBuckets = zv4;
                    }
                }
                "dbkts" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["DecommissionedBuckets"])?;
                        bts = r;
                        let mut zv7 = std::mem::take(&mut z.DecommissionedBuckets);
                        zv7.clear();
                        for zv8 in 0..n {
                            let mut zv6 = msgp::vec_default(&zv7);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["DecommissionedBuckets", &zv8.to_string()])?;
                            zv6 = v.into();
                            bts = r;
                            zv7.push(zv6);
                        }
                        z.DecommissionedBuckets = zv7;
                    }
                }
                "bkt" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Bucket"])?;
                    z.Bucket = v.into();
                    bts = r;
                }
                "pfx" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Prefix"])?;
                    z.Prefix = v.into();
                    bts = r;
                }
                "obj" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Object"])?;
                    z.Object = v.into();
                    bts = r;
                }
                "id" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["ItemsDecommissioned"])?;
                    z.ItemsDecommissioned = v as _;
                    bts = r;
                }
                "idf" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["ItemsDecommissionFailed"])?;
                    z.ItemsDecommissionFailed = v as _;
                    bts = r;
                }
                "bd" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["BytesDone"])?;
                    z.BytesDone = v as _;
                    bts = r;
                }
                "bf" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["BytesFailed"])?;
                    z.BytesFailed = v as _;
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

impl PoolStatus {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 4);
        o = msgp::AppendString(o, "id");
        o = msgp::AppendInt(o, (*(&z.ID)) as i64);
        o = msgp::AppendString(o, "cl");
        o = msgp::AppendString(o, (&z.CmdLine));
        o = msgp::AppendString(o, "lu");
        o = msgp::AppendGoTime(o, (*(&z.LastUpdate)).clone());
        o = msgp::AppendString(o, "dec");
        match (&z.Decommission).as_ref() {
            None => { o = msgp::AppendNil(o); }
            Some(zv1) => {
            o = msgp::Wrap(zv1.MarshalMsg(o), &[])?;
            }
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
                "id" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["ID"])?;
                    z.ID = v as _;
                    bts = r;
                }
                "cl" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["CmdLine"])?;
                    z.CmdLine = v.into();
                    bts = r;
                }
                "lu" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["LastUpdate"])?;
                    z.LastUpdate = v;
                    bts = r;
                }
                "dec" => {
                    if msgp::IsNil(bts) {
                        bts = msgp::ReadNilBytes(bts)?;
                        z.Decommission = None;
                    } else {
                        let mut zv2 = msgp::opt_default(&z.Decommission);
                        bts = msgp::Wrap(zv2.UnmarshalMsg(bts), &["Decommission"])?;
                        z.Decommission = Some(zv2);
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

impl decomError {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 1);
        o = msgp::AppendString(o, "Err");
        o = msgp::AppendString(o, (&z.Err));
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
                "Err" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Err"])?;
                    z.Err = v.into();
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

impl poolMeta {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 2);
        o = msgp::AppendString(o, "v");
        o = msgp::AppendInt(o, (*(&z.Version)) as i64);
        o = msgp::AppendString(o, "pls");
        o = msgp::AppendArrayHeader(o, (&z.Pools).len() as u32);
        for zv1 in (&z.Pools).iter() {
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
                "v" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["Version"])?;
                    z.Version = v as _;
                    bts = r;
                }
                "pls" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["Pools"])?;
                        bts = r;
                        let mut zv3 = std::mem::take(&mut z.Pools);
                        zv3.clear();
                        for zv4 in 0..n {
                            let mut zv2 = msgp::vec_default(&zv3);
                            bts = msgp::Wrap(zv2.UnmarshalMsg(bts), &["Pools", &zv4.to_string()])?;
                            zv3.push(zv2);
                        }
                        z.Pools = zv3;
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

impl poolSpaceInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 3);
        o = msgp::AppendString(o, "Free");
        o = msgp::AppendInt64(o, (*(&z.Free)) as i64);
        o = msgp::AppendString(o, "Total");
        o = msgp::AppendInt64(o, (*(&z.Total)) as i64);
        o = msgp::AppendString(o, "Used");
        o = msgp::AppendInt64(o, (*(&z.Used)) as i64);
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
                "Free" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["Free"])?;
                    z.Free = v as _;
                    bts = r;
                }
                "Total" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["Total"])?;
                    z.Total = v as _;
                    bts = r;
                }
                "Used" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["Used"])?;
                    z.Used = v as _;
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

