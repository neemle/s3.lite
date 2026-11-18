//! PORT OF go-src/cmd/local-locker_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![warn(unused_must_use)] #![allow(unused_assignments)]
use super::*;
use crate::prelude::*;

impl LockRequesterInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 9);
        o = msgp::append_string(o, "Name");
        o = msgp::append_string(o, &z.name);
        o = msgp::append_string(o, "Writer");
        o = msgp::append_bool(o, *(&z.writer));
        o = msgp::append_string(o, "UID");
        o = msgp::append_string(o, &z.uid);
        o = msgp::append_string(o, "Timestamp");
        o = msgp::append_int64(o, (*(&z.timestamp)) as i64);
        o = msgp::append_string(o, "TimeLastRefresh");
        o = msgp::append_int64(o, (*(&z.time_last_refresh)) as i64);
        o = msgp::append_string(o, "Source");
        o = msgp::append_string(o, &z.source);
        o = msgp::append_string(o, "Group");
        o = msgp::append_bool(o, *(&z.group));
        o = msgp::append_string(o, "Owner");
        o = msgp::append_string(o, &z.owner);
        o = msgp::append_string(o, "Quorum");
        o = msgp::append_int(o, (*(&z.quorum)) as i64);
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
                "Name" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Name"])?;
                    z.name = v.into();
                    bytes = r;
                }
                "Writer" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["Writer"])?;
                    z.writer = v;
                    bytes = r;
                }
                "UID" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["UID"])?;
                    z.uid = v.into();
                    bytes = r;
                }
                "Timestamp" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["Timestamp"])?;
                    z.timestamp = v as _;
                    bytes = r;
                }
                "TimeLastRefresh" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["TimeLastRefresh"])?;
                    z.time_last_refresh = v as _;
                    bytes = r;
                }
                "Source" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Source"])?;
                    z.source = v.into();
                    bytes = r;
                }
                "Group" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["Group"])?;
                    z.group = v;
                    bytes = r;
                }
                "Owner" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Owner"])?;
                    z.owner = v.into();
                    bytes = r;
                }
                "Quorum" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bytes), &["Quorum"])?;
                    z.quorum = v as _;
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

impl LockStats {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 6);
        o = msgp::append_string(o, "Total");
        o = msgp::append_int(o, (*(&z.total)) as i64);
        o = msgp::append_string(o, "Writes");
        o = msgp::append_int(o, (*(&z.writes)) as i64);
        o = msgp::append_string(o, "Reads");
        o = msgp::append_int(o, (*(&z.reads)) as i64);
        o = msgp::append_string(o, "LockQueue");
        o = msgp::append_int(o, (*(&z.lock_queue)) as i64);
        o = msgp::append_string(o, "LocksAbandoned");
        o = msgp::append_int(o, (*(&z.locks_abandoned)) as i64);
        o = msgp::append_string(o, "LastCleanup");
        match z.last_cleanup.as_ref() {
            None => { o = msgp::append_nil(o); }
            Some(zv1) => {
            o = msgp::append_go_time(o, (*zv1).clone());
            }
        }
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
                "Total" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bytes), &["Total"])?;
                    z.total = v as _;
                    bytes = r;
                }
                "Writes" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bytes), &["Writes"])?;
                    z.writes = v as _;
                    bytes = r;
                }
                "Reads" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bytes), &["Reads"])?;
                    z.reads = v as _;
                    bytes = r;
                }
                "LockQueue" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bytes), &["LockQueue"])?;
                    z.lock_queue = v as _;
                    bytes = r;
                }
                "LocksAbandoned" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bytes), &["LocksAbandoned"])?;
                    z.locks_abandoned = v as _;
                    bytes = r;
                }
                "LastCleanup" => {
                    if msgp::is_nil(bytes) {
                        bytes = msgp::read_nil_bytes(bytes)?;
                        z.last_cleanup = None;
                    } else {
                        let mut zv2 = msgp::opt_default(&z.last_cleanup);
                        let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["LastCleanup"])?;
                        zv2 = v;
                        bytes = r;
                        z.last_cleanup = Some(zv2);
                    }
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

// MANUAL(msgp_gen): localLockMap: named map type map[string][]lockRequesterInfo (needs a manual codec)

// ===== HAND-PORTED (kept by scripts/msgp_gen.py when it regenerates this file; bodies are 1:1 from the Go *_gen.go) =====

// PORTED(msgp): localLockMap is a Go map type (map[string][]lockRequesterInfo); the Rust alias of HashMap cannot
// carry methods, so the codec is a pair of free functions.
pub fn local_lock_map_marshal_msg(local_lock_map: &LocalLockMap, bytes: Vec<u8>) -> Result<Vec<u8>> {
    let mut o = bytes;
    o = msgp::append_map_header(o, local_lock_map.len() as u32);
    for (k, v) in local_lock_map.iter() {
        o = msgp::append_string(o, k);
        o = msgp::append_array_header(o, v.len() as u32);
        for (i, e) in v.iter().enumerate() {
            o = msgp::wrap(e.marshal_msg(o), &[k, &i.to_string()])?;
        }
    }
    Ok(o)
}

pub fn local_lock_map_unmarshal_msg<'a>(local_lock_map: &mut LocalLockMap, bytes: &'a [u8]) -> Result<&'a [u8]> {
    let (mut n, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
    local_lock_map.clear();
    while n > 0 {
        n -= 1;
        let (k, r) = msgp::wrap(msgp::read_string_bytes(bytes), &[])?;
        let (count, mut r) = msgp::wrap(msgp::read_array_header_bytes(r), &[&k])?;
        if count as usize > r.len() {
            return Err(msgp::err_short_bytes());
        }
        let mut v: Vec<LockRequesterInfo> = Vec::with_capacity(count as usize);
        for i in 0..count {
            let mut e = LockRequesterInfo::default();
            r = msgp::wrap(e.unmarshal_msg(r), &[&k, &i.to_string()])?;
            v.push(e);
        }
        local_lock_map.insert(k, v);
        bytes = r;
    }
    Ok(bytes)
}
