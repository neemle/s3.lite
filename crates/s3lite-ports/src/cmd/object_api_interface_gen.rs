//! PORT OF go-src/cmd/object-api-interface_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl ExpirationOptions {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 2);
        o = msgp::append_string(o, "Expire");
        o = msgp::append_bool(o, *(&z.expire));
        o = msgp::append_string(o, "CheckedAllPools");
        o = msgp::append_bool(o, *(&z.checked_all_pools));
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "Expire" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["Expire"])?;
                    z.expire = v;
                    bts = r;
                }
                "CheckedAllPools" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["CheckedAllPools"])?;
                    z.checked_all_pools = v;
                    bts = r;
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl MakeBucketOptions {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 5);
        o = msgp::append_string(o, "LockEnabled");
        o = msgp::append_bool(o, *(&z.lock_enabled));
        o = msgp::append_string(o, "VersioningEnabled");
        o = msgp::append_bool(o, *(&z.versioning_enabled));
        o = msgp::append_string(o, "ForceCreate");
        o = msgp::append_bool(o, *(&z.force_create));
        o = msgp::append_string(o, "CreatedAt");
        o = msgp::append_go_time(o, (*(&z.created_at)).clone());
        o = msgp::append_string(o, "NoLock");
        o = msgp::append_bool(o, *(&z.no_lock));
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "LockEnabled" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["LockEnabled"])?;
                    z.lock_enabled = v;
                    bts = r;
                }
                "VersioningEnabled" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["VersioningEnabled"])?;
                    z.versioning_enabled = v;
                    bts = r;
                }
                "ForceCreate" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["ForceCreate"])?;
                    z.force_create = v;
                    bts = r;
                }
                "CreatedAt" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["CreatedAt"])?;
                    z.created_at = v;
                    bts = r;
                }
                "NoLock" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["NoLock"])?;
                    z.no_lock = v;
                    bts = r;
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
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
pub fn walk_versions_sort_order_marshal_msg(z: &WalkVersionsSortOrder, b: Vec<u8>) -> Result<Vec<u8>> {
    Ok(msgp::append_uint8(b, *z))
}

pub fn walk_versions_sort_order_unmarshal_msg<'a>(z: &mut WalkVersionsSortOrder, bts: &'a [u8]) -> Result<&'a [u8]> {
    let (v, r) = msgp::wrap(msgp::read_uint8_bytes(bts), &[])?;
    *z = v;
    Ok(r)
}

// PORTED(msgp): WalkOptions (Go: map of 5; the Filter func is `msg:"-"` and is not written; Limit is an `int`).
impl WalkOptions {
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 5);
        o = msgp::append_string(o, "Marker");
        o = msgp::append_string(o, &z.marker);
        o = msgp::append_string(o, "LatestOnly");
        o = msgp::append_bool(o, z.latest_only);
        o = msgp::append_string(o, "AskDisks");
        o = msgp::append_string(o, &z.ask_disks);
        o = msgp::append_string(o, "VersionsSort");
        o = msgp::append_uint8(o, z.versions_sort);
        o = msgp::append_string(o, "Limit");
        o = msgp::append_int(o, z.limit as i64);
        Ok(o)
    }

    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut n, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "Marker" => (z.marker, bts) = msgp::wrap(msgp::read_string_bytes(bts), &["Marker"])?,
                "LatestOnly" => (z.latest_only, bts) = msgp::wrap(msgp::read_bool_bytes(bts), &["LatestOnly"])?,
                "AskDisks" => (z.ask_disks, bts) = msgp::wrap(msgp::read_string_bytes(bts), &["AskDisks"])?,
                "VersionsSort" => (z.versions_sort, bts) = msgp::wrap(msgp::read_uint8_bytes(bts), &["VersionsSort"])?,
                "Limit" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bts), &["Limit"])?;
                    z.limit = v as i32;
                    bts = r;
                }
                _ => bts = msgp::wrap(msgp::skip(bts), &[])?,
            }
        }
        Ok(bts)
    }
}
