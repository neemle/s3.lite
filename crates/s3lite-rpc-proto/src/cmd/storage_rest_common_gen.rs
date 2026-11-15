//! PORT OF go-src/cmd/storage-rest-common_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
//! Hand-adapted after generation: the messages are generic over the usage-cache payload types (see `UsageMsgp`), so
//! `scripts/msgp_gen.py` must not be re-run over this file (it no longer finds it under `src/`).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl<C: UsageMsgp> nsScannerOptions<C> {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 3);
        o = msgp::AppendString(o, "id");
        o = msgp::AppendString(o, (&z.DiskID));
        o = msgp::AppendString(o, "m");
        o = msgp::AppendInt(o, (*(&z.ScanMode)) as i64);
        o = msgp::AppendString(o, "c");
        match (&z.Cache).as_ref() {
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
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["DiskID"])?;
                    z.DiskID = v.into();
                    bts = r;
                }
                "m" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["ScanMode"])?;
                    z.ScanMode = v as _;
                    bts = r;
                }
                "c" => {
                    if msgp::IsNil(bts) {
                        bts = msgp::ReadNilBytes(bts)?;
                        z.Cache = None;
                    } else {
                        let mut zv2 = msgp::opt_box_default(&z.Cache);
                        bts = msgp::Wrap(zv2.UnmarshalMsg(bts), &["Cache"])?;
                        z.Cache = Some(Box::new(zv2));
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

impl<E: UsageMsgp, C: UsageMsgp> nsScannerResp<E, C> {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 2);
        o = msgp::AppendString(o, "u");
        match (&z.Update).as_ref() {
            None => { o = msgp::AppendNil(o); }
            Some(zv1) => {
            o = msgp::Wrap(zv1.MarshalMsg(o), &[])?;
            }
        }
        o = msgp::AppendString(o, "f");
        match (&z.Final).as_ref() {
            None => { o = msgp::AppendNil(o); }
            Some(zv2) => {
            o = msgp::Wrap(zv2.MarshalMsg(o), &[])?;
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
                "u" => {
                    if msgp::IsNil(bts) {
                        bts = msgp::ReadNilBytes(bts)?;
                        z.Update = None;
                    } else {
                        let mut zv3 = msgp::opt_box_default(&z.Update);
                        bts = msgp::Wrap(zv3.UnmarshalMsg(bts), &["Update"])?;
                        z.Update = Some(Box::new(zv3));
                    }
                }
                "f" => {
                    if msgp::IsNil(bts) {
                        bts = msgp::ReadNilBytes(bts)?;
                        z.Final = None;
                    } else {
                        let mut zv4 = msgp::opt_box_default(&z.Final);
                        bts = msgp::Wrap(zv4.UnmarshalMsg(bts), &["Final"])?;
                        z.Final = Some(Box::new(zv4));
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

