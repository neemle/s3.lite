//! PORT OF go-src/cmd/mrf_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl PartialOperation {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 8);
        o = msgp::AppendString(o, "Bucket");
        o = msgp::AppendString(o, (&z.Bucket));
        o = msgp::AppendString(o, "Object");
        o = msgp::AppendString(o, (&z.Object));
        o = msgp::AppendString(o, "VersionID");
        o = msgp::AppendString(o, (&z.VersionID));
        o = msgp::AppendString(o, "Versions");
        o = msgp::AppendBytes(o, &(&z.Versions)[..]);
        o = msgp::AppendString(o, "SetIndex");
        o = msgp::AppendInt(o, (*(&z.SetIndex)) as i64);
        o = msgp::AppendString(o, "PoolIndex");
        o = msgp::AppendInt(o, (*(&z.PoolIndex)) as i64);
        o = msgp::AppendString(o, "Queued");
        o = msgp::AppendGoTime(o, (*(&z.Queued)).clone());
        o = msgp::AppendString(o, "BitrotScan");
        o = msgp::AppendBool(o, *(&z.BitrotScan));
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
                "Bucket" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Bucket"])?;
                    z.Bucket = v.into();
                    bts = r;
                }
                "Object" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Object"])?;
                    z.Object = v.into();
                    bts = r;
                }
                "VersionID" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["VersionID"])?;
                    z.VersionID = v.into();
                    bts = r;
                }
                "Versions" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBytesBytes(bts), &["Versions"])?;
                    z.Versions = v;
                    bts = r;
                }
                "SetIndex" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["SetIndex"])?;
                    z.SetIndex = v as _;
                    bts = r;
                }
                "PoolIndex" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["PoolIndex"])?;
                    z.PoolIndex = v as _;
                    bts = r;
                }
                "Queued" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["Queued"])?;
                    z.Queued = v;
                    bts = r;
                }
                "BitrotScan" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["BitrotScan"])?;
                    z.BitrotScan = v;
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

