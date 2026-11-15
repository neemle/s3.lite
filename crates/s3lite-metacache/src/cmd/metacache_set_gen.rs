//! PORT OF go-src/cmd/metacache-set_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl listPathOptions {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 19);
        o = msgp::AppendString(o, "ID");
        o = msgp::AppendString(o, (&z.ID));
        o = msgp::AppendString(o, "Bucket");
        o = msgp::AppendString(o, (&z.Bucket));
        o = msgp::AppendString(o, "BaseDir");
        o = msgp::AppendString(o, (&z.BaseDir));
        o = msgp::AppendString(o, "Prefix");
        o = msgp::AppendString(o, (&z.Prefix));
        o = msgp::AppendString(o, "FilterPrefix");
        o = msgp::AppendString(o, (&z.FilterPrefix));
        o = msgp::AppendString(o, "Marker");
        o = msgp::AppendString(o, (&z.Marker));
        o = msgp::AppendString(o, "Limit");
        o = msgp::AppendInt(o, (*(&z.Limit)) as i64);
        o = msgp::AppendString(o, "AskDisks");
        o = msgp::AppendString(o, (&z.AskDisks));
        o = msgp::AppendString(o, "InclDeleted");
        o = msgp::AppendBool(o, *(&z.InclDeleted));
        o = msgp::AppendString(o, "Recursive");
        o = msgp::AppendBool(o, *(&z.Recursive));
        o = msgp::AppendString(o, "Separator");
        o = msgp::AppendString(o, (&z.Separator));
        o = msgp::AppendString(o, "Create");
        o = msgp::AppendBool(o, *(&z.Create));
        o = msgp::AppendString(o, "IncludeDirectories");
        o = msgp::AppendBool(o, *(&z.IncludeDirectories));
        o = msgp::AppendString(o, "Transient");
        o = msgp::AppendBool(o, *(&z.Transient));
        o = msgp::AppendString(o, "Versioned");
        o = msgp::AppendBool(o, *(&z.Versioned));
        o = msgp::AppendString(o, "V1");
        o = msgp::AppendBool(o, *(&z.V1));
        o = msgp::AppendString(o, "StopDiskAtLimit");
        o = msgp::AppendBool(o, *(&z.StopDiskAtLimit));
        o = msgp::AppendString(o, "pool");
        o = msgp::AppendInt(o, (*(&z.pool)) as i64);
        o = msgp::AppendString(o, "set");
        o = msgp::AppendInt(o, (*(&z.set)) as i64);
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
                "ID" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ID"])?;
                    z.ID = v.into();
                    bts = r;
                }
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
                "Prefix" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Prefix"])?;
                    z.Prefix = v.into();
                    bts = r;
                }
                "FilterPrefix" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["FilterPrefix"])?;
                    z.FilterPrefix = v.into();
                    bts = r;
                }
                "Marker" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Marker"])?;
                    z.Marker = v.into();
                    bts = r;
                }
                "Limit" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["Limit"])?;
                    z.Limit = v as _;
                    bts = r;
                }
                "AskDisks" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["AskDisks"])?;
                    z.AskDisks = v.into();
                    bts = r;
                }
                "InclDeleted" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["InclDeleted"])?;
                    z.InclDeleted = v;
                    bts = r;
                }
                "Recursive" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Recursive"])?;
                    z.Recursive = v;
                    bts = r;
                }
                "Separator" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Separator"])?;
                    z.Separator = v.into();
                    bts = r;
                }
                "Create" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Create"])?;
                    z.Create = v;
                    bts = r;
                }
                "IncludeDirectories" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["IncludeDirectories"])?;
                    z.IncludeDirectories = v;
                    bts = r;
                }
                "Transient" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Transient"])?;
                    z.Transient = v;
                    bts = r;
                }
                "Versioned" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Versioned"])?;
                    z.Versioned = v;
                    bts = r;
                }
                "V1" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["V1"])?;
                    z.V1 = v;
                    bts = r;
                }
                "StopDiskAtLimit" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["StopDiskAtLimit"])?;
                    z.StopDiskAtLimit = v;
                    bts = r;
                }
                "pool" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["pool"])?;
                    z.pool = v as _;
                    bts = r;
                }
                "set" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["set"])?;
                    z.set = v as _;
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

