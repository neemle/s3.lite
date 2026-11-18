//! PORT OF go-src/cmd/object-api-interface_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl ExpirationOptions {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 2);
        o = msgp::append_string(o, "Expire");
        o = msgp::append_bool(o, *(&z.expire));
        o = msgp::append_string(o, "CheckedAllPools");
        o = msgp::append_bool(o, *(&z.checked_all_pools));
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "Expire" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["Expire"])?;
                    z.expire = v;
                    bytes = r;
                }
                "CheckedAllPools" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["CheckedAllPools"])?;
                    z.checked_all_pools = v;
                    bytes = r;
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

impl MakeBucketOptions {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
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
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "LockEnabled" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["LockEnabled"])?;
                    z.lock_enabled = v;
                    bytes = r;
                }
                "VersioningEnabled" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["VersioningEnabled"])?;
                    z.versioning_enabled = v;
                    bytes = r;
                }
                "ForceCreate" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["ForceCreate"])?;
                    z.force_create = v;
                    bytes = r;
                }
                "CreatedAt" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["CreatedAt"])?;
                    z.created_at = v;
                    bytes = r;
                }
                "NoLock" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["NoLock"])?;
                    z.no_lock = v;
                    bytes = r;
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

// MANUAL(msgp_gen): WalkOptions: cannot encode Go type func(info FileInfo) bool
// MANUAL(msgp_gen): WalkVersionsSortOrder: Rust alias: fields are encoded inline

// ===== HAND-PORTED (kept by scripts/msgp_gen.py when it regenerates this file; bodies are 1:1 from the Go *_gen.go) =====

// PORTED(msgp): WalkVersionsSortOrder is a Go uint8 type, an alias of u8 here: free functions.
pub fn walk_versions_sort_order_marshal_msg(walk_versions_sort_order: &WalkVersionsSortOrder, bytes: Vec<u8>) -> Result<Vec<u8>> {
    Ok(msgp::append_uint8(bytes, *walk_versions_sort_order))
}

pub fn walk_versions_sort_order_unmarshal_msg<'a>(walk_versions_sort_order: &mut WalkVersionsSortOrder, bytes: &'a [u8]) -> Result<&'a [u8]> {
    let (v, r) = msgp::wrap(msgp::read_uint8_bytes(bytes), &[])?;
    *walk_versions_sort_order = v;
    Ok(r)
}

// PORTED(msgp): WalkOptions (Go: map of 5; the Filter func is `msg:"-"` and is not written; Limit is an `int`).
impl WalkOptions {
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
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

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut n, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "Marker" => (z.marker, bytes) = msgp::wrap(msgp::read_string_bytes(bytes), &["Marker"])?,
                "LatestOnly" => (z.latest_only, bytes) = msgp::wrap(msgp::read_bool_bytes(bytes), &["LatestOnly"])?,
                "AskDisks" => (z.ask_disks, bytes) = msgp::wrap(msgp::read_string_bytes(bytes), &["AskDisks"])?,
                "VersionsSort" => (z.versions_sort, bytes) = msgp::wrap(msgp::read_uint8_bytes(bytes), &["VersionsSort"])?,
                "Limit" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bytes), &["Limit"])?;
                    z.limit = v as i32;
                    bytes = r;
                }
                _ => bytes = msgp::wrap(msgp::skip(bytes), &[])?,
            }
        }
        Ok(bytes)
    }
}
