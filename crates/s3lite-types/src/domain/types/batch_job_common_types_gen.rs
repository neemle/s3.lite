//! msgp codecs (generated shape, hand-kept) of the batch job common types; they live with the types (inherent impls
//! must sit in the crate of the type). The wire format is the Go `msgp` map encoding, unchanged.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::vendor::msgp;

impl BatchJobSnowball {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 6);
        o = msgp::AppendString(o, "Disable");
        match (&z.Disable).as_ref() {
            None => { o = msgp::AppendNil(o); }
            Some(zv1) => {
            o = msgp::AppendBool(o, *zv1);
            }
        }
        o = msgp::AppendString(o, "Batch");
        match (&z.Batch).as_ref() {
            None => { o = msgp::AppendNil(o); }
            Some(zv2) => {
            o = msgp::AppendInt(o, (*zv2) as i64);
            }
        }
        o = msgp::AppendString(o, "InMemory");
        match (&z.InMemory).as_ref() {
            None => { o = msgp::AppendNil(o); }
            Some(zv3) => {
            o = msgp::AppendBool(o, *zv3);
            }
        }
        o = msgp::AppendString(o, "Compress");
        match (&z.Compress).as_ref() {
            None => { o = msgp::AppendNil(o); }
            Some(zv4) => {
            o = msgp::AppendBool(o, *zv4);
            }
        }
        o = msgp::AppendString(o, "SmallerThan");
        match (&z.SmallerThan).as_ref() {
            None => { o = msgp::AppendNil(o); }
            Some(zv5) => {
            o = msgp::AppendString(o, zv5);
            }
        }
        o = msgp::AppendString(o, "SkipErrs");
        match (&z.SkipErrs).as_ref() {
            None => { o = msgp::AppendNil(o); }
            Some(zv6) => {
            o = msgp::AppendBool(o, *zv6);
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
                "Disable" => {
                    if msgp::IsNil(bts) {
                        bts = msgp::ReadNilBytes(bts)?;
                        z.Disable = None;
                    } else {
                        let mut zv7 = msgp::opt_default(&z.Disable);
                        let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Disable"])?;
                        zv7 = v;
                        bts = r;
                        z.Disable = Some(zv7);
                    }
                }
                "Batch" => {
                    if msgp::IsNil(bts) {
                        bts = msgp::ReadNilBytes(bts)?;
                        z.Batch = None;
                    } else {
                        let mut zv8 = msgp::opt_default(&z.Batch);
                        let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["Batch"])?;
                        zv8 = v as _;
                        bts = r;
                        z.Batch = Some(zv8);
                    }
                }
                "InMemory" => {
                    if msgp::IsNil(bts) {
                        bts = msgp::ReadNilBytes(bts)?;
                        z.InMemory = None;
                    } else {
                        let mut zv9 = msgp::opt_default(&z.InMemory);
                        let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["InMemory"])?;
                        zv9 = v;
                        bts = r;
                        z.InMemory = Some(zv9);
                    }
                }
                "Compress" => {
                    if msgp::IsNil(bts) {
                        bts = msgp::ReadNilBytes(bts)?;
                        z.Compress = None;
                    } else {
                        let mut zv10 = msgp::opt_default(&z.Compress);
                        let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Compress"])?;
                        zv10 = v;
                        bts = r;
                        z.Compress = Some(zv10);
                    }
                }
                "SmallerThan" => {
                    if msgp::IsNil(bts) {
                        bts = msgp::ReadNilBytes(bts)?;
                        z.SmallerThan = None;
                    } else {
                        let mut zv11 = msgp::opt_default(&z.SmallerThan);
                        let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["SmallerThan"])?;
                        zv11 = v.into();
                        bts = r;
                        z.SmallerThan = Some(zv11);
                    }
                }
                "SkipErrs" => {
                    if msgp::IsNil(bts) {
                        bts = msgp::ReadNilBytes(bts)?;
                        z.SkipErrs = None;
                    } else {
                        let mut zv12 = msgp::opt_default(&z.SkipErrs);
                        let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["SkipErrs"])?;
                        zv12 = v;
                        bts = r;
                        z.SkipErrs = Some(zv12);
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

impl BatchJobSizeFilter {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 2);
        o = msgp::AppendString(o, "UpperBound");
        o = msgp::Wrap((&z.UpperBound).MarshalMsg(o), &[])?;
        o = msgp::AppendString(o, "LowerBound");
        o = msgp::Wrap((&z.LowerBound).MarshalMsg(o), &[])?;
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
                "UpperBound" => {
                    bts = msgp::Wrap(z.UpperBound.UnmarshalMsg(bts), &["UpperBound"])?;
                }
                "LowerBound" => {
                    bts = msgp::Wrap(z.LowerBound.UnmarshalMsg(bts), &["LowerBound"])?;
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl BatchJobSize {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = b;
        o = msgp::AppendInt64(o, (*(&self.0)) as i64);
        Ok(o)
    }

    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let mut bts = bts;
        let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["BatchJobSize"])?;
        self.0 = v as _;
        bts = r;
        Ok(bts)
    }
}

impl BatchJobRetry {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 2);
        o = msgp::AppendString(o, "Attempts");
        o = msgp::AppendInt(o, (*(&z.Attempts)) as i64);
        o = msgp::AppendString(o, "Delay");
        o = msgp::AppendDuration(o, *(&z.Delay) as i64);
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
                "Attempts" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["Attempts"])?;
                    z.Attempts = v as _;
                    bts = r;
                }
                "Delay" => {
                    let (v, r) = msgp::Wrap(msgp::ReadDurationBytes(bts), &["Delay"])?;
                    z.Delay = v as _;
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

impl BatchJobNotification {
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

impl BatchJobKV {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 2);
        o = msgp::AppendString(o, "Key");
        o = msgp::AppendString(o, (&z.Key));
        o = msgp::AppendString(o, "Value");
        o = msgp::AppendString(o, (&z.Value));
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
                "Key" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Key"])?;
                    z.Key = v.into();
                    bts = r;
                }
                "Value" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Value"])?;
                    z.Value = v.into();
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

