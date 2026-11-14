//! PORT OF go-src/cmd/metacache-walk_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl WalkDirOptions {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 8);
        o = msgp::AppendString(o, "Bucket");
        o = msgp::AppendString(o, (&z.Bucket));
        o = msgp::AppendString(o, "BaseDir");
        o = msgp::AppendString(o, (&z.BaseDir));
        o = msgp::AppendString(o, "Recursive");
        o = msgp::AppendBool(o, *(&z.Recursive));
        o = msgp::AppendString(o, "ReportNotFound");
        o = msgp::AppendBool(o, *(&z.ReportNotFound));
        o = msgp::AppendString(o, "FilterPrefix");
        o = msgp::AppendString(o, (&z.FilterPrefix));
        o = msgp::AppendString(o, "ForwardTo");
        o = msgp::AppendString(o, (&z.ForwardTo));
        o = msgp::AppendString(o, "Limit");
        o = msgp::AppendInt(o, (*(&z.Limit)) as i64);
        o = msgp::AppendString(o, "DiskID");
        o = msgp::AppendString(o, (&z.DiskID));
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
                "BaseDir" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["BaseDir"])?;
                    z.BaseDir = v.into();
                    bts = r;
                }
                "Recursive" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Recursive"])?;
                    z.Recursive = v;
                    bts = r;
                }
                "ReportNotFound" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["ReportNotFound"])?;
                    z.ReportNotFound = v;
                    bts = r;
                }
                "FilterPrefix" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["FilterPrefix"])?;
                    z.FilterPrefix = v.into();
                    bts = r;
                }
                "ForwardTo" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ForwardTo"])?;
                    z.ForwardTo = v.into();
                    bts = r;
                }
                "Limit" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["Limit"])?;
                    z.Limit = v as _;
                    bts = r;
                }
                "DiskID" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["DiskID"])?;
                    z.DiskID = v.into();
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

