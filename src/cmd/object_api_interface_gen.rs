//! PORT OF go-src/cmd/object-api-interface_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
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

// ===== HAND-PORTED (kept by scripts/msgp_gen.py when it regenerates this file; bodies are 1:1 from the Go *_gen.go) =====

// PORTED(msgp): WalkVersionsSortOrder is a Go uint8 type, an alias of u8 here: free functions.
pub fn WalkVersionsSortOrder_MarshalMsg(z: &WalkVersionsSortOrder, b: Vec<u8>) -> Result<Vec<u8>> {
    Ok(msgp::AppendUint8(b, *z))
}

pub fn WalkVersionsSortOrder_UnmarshalMsg<'a>(z: &mut WalkVersionsSortOrder, bts: &'a [u8]) -> Result<&'a [u8]> {
    let (v, r) = msgp::Wrap(msgp::ReadUint8Bytes(bts), &[])?;
    *z = v;
    Ok(r)
}

// PORTED(msgp): WalkOptions (Go: map of 5; the Filter func is `msg:"-"` and is not written; Limit is an `int`).
impl WalkOptions {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 5);
        o = msgp::AppendString(o, "Marker");
        o = msgp::AppendString(o, &z.Marker);
        o = msgp::AppendString(o, "LatestOnly");
        o = msgp::AppendBool(o, z.LatestOnly);
        o = msgp::AppendString(o, "AskDisks");
        o = msgp::AppendString(o, &z.AskDisks);
        o = msgp::AppendString(o, "VersionsSort");
        o = msgp::AppendUint8(o, z.VersionsSort);
        o = msgp::AppendString(o, "Limit");
        o = msgp::AppendInt(o, z.Limit as i64);
        Ok(o)
    }

    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut n, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "Marker" => (z.Marker, bts) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Marker"])?,
                "LatestOnly" => (z.LatestOnly, bts) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["LatestOnly"])?,
                "AskDisks" => (z.AskDisks, bts) = msgp::Wrap(msgp::ReadStringBytes(bts), &["AskDisks"])?,
                "VersionsSort" => (z.VersionsSort, bts) = msgp::Wrap(msgp::ReadUint8Bytes(bts), &["VersionsSort"])?,
                "Limit" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["Limit"])?;
                    z.Limit = v as i32;
                    bts = r;
                }
                _ => bts = msgp::Wrap(msgp::Skip(bts), &[])?,
            }
        }
        Ok(bts)
    }
}
