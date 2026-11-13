//! PORT OF go-src/cmd/object-api-interface_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
use super::*;
use crate::prelude::*;

impl BucketOptions {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 3);
        o = msgp::AppendString(o, "Deleted");
        o = msgp::AppendBool(o, *(&z.Deleted));
        o = msgp::AppendString(o, "Cached");
        o = msgp::AppendBool(o, *(&z.Cached));
        o = msgp::AppendString(o, "NoMetadata");
        o = msgp::AppendBool(o, *(&z.NoMetadata));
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
                "Deleted" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Deleted"])?;
                    z.Deleted = v;
                    bts = r;
                }
                "Cached" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Cached"])?;
                    z.Cached = v;
                    bts = r;
                }
                "NoMetadata" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["NoMetadata"])?;
                    z.NoMetadata = v;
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

impl ExpirationOptions {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 2);
        o = msgp::AppendString(o, "Expire");
        o = msgp::AppendBool(o, *(&z.Expire));
        o = msgp::AppendString(o, "CheckedAllPools");
        o = msgp::AppendBool(o, *(&z.CheckedAllPools));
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
                "Expire" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Expire"])?;
                    z.Expire = v;
                    bts = r;
                }
                "CheckedAllPools" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["CheckedAllPools"])?;
                    z.CheckedAllPools = v;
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

impl MakeBucketOptions {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 5);
        o = msgp::AppendString(o, "LockEnabled");
        o = msgp::AppendBool(o, *(&z.LockEnabled));
        o = msgp::AppendString(o, "VersioningEnabled");
        o = msgp::AppendBool(o, *(&z.VersioningEnabled));
        o = msgp::AppendString(o, "ForceCreate");
        o = msgp::AppendBool(o, *(&z.ForceCreate));
        o = msgp::AppendString(o, "CreatedAt");
        o = msgp::AppendGoTime(o, (*(&z.CreatedAt)).clone());
        o = msgp::AppendString(o, "NoLock");
        o = msgp::AppendBool(o, *(&z.NoLock));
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
                "LockEnabled" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["LockEnabled"])?;
                    z.LockEnabled = v;
                    bts = r;
                }
                "VersioningEnabled" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["VersioningEnabled"])?;
                    z.VersioningEnabled = v;
                    bts = r;
                }
                "ForceCreate" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["ForceCreate"])?;
                    z.ForceCreate = v;
                    bts = r;
                }
                "CreatedAt" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["CreatedAt"])?;
                    z.CreatedAt = v;
                    bts = r;
                }
                "NoLock" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["NoLock"])?;
                    z.NoLock = v;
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

// MANUAL(msgp_gen): WalkOptions: cannot encode Go type func(info FileInfo) bool
// MANUAL(msgp_gen): WalkVersionsSortOrder: Rust alias: fields are encoded inline
