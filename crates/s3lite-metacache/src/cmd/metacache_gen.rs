//! PORT OF go-src/cmd/metacache_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// MANUAL(msgp_gen): metacache: Rust type name collides with the metacache module (hand port needed)
// MANUAL(msgp_gen): scanStatus: Rust alias: fields are encoded inline

// ===== HAND-PORTED (kept by scripts/msgp_gen.py when it regenerates this file; bodies are 1:1 from the Go *_gen.go) =====

// PORTED(msgp): scanStatus is a Go uint8 type, an alias of u8 here: a free function.
pub fn scan_status_marshal_msg(scan_status: &ScanStatus, bytes: Vec<u8>) -> Result<Vec<u8>> {
    Ok(msgp::append_uint8(bytes, *scan_status))
}

// PORTED(msgp): metacache (Go: map of 13, -unexported; short keys). The Rust type lives in the module of the same
// name, so the impl is addressed by its full path.
impl crate::cmd::metacache::Metacache {
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut out = bytes;
        out = msgp::append_map_header(out, 13);
        out = msgp::append_string(out, "end");
        out = msgp::append_go_time(out, z.ended);
        out = msgp::append_string(out, "st");
        out = msgp::append_go_time(out, z.started);
        out = msgp::append_string(out, "lh");
        out = msgp::append_go_time(out, z.last_handout);
        out = msgp::append_string(out, "u");
        out = msgp::append_go_time(out, z.last_update);
        out = msgp::append_string(out, "b");
        out = msgp::append_string(out, &z.bucket);
        out = msgp::append_string(out, "flt");
        out = msgp::append_string(out, &z.filter);
        out = msgp::append_string(out, "id");
        out = msgp::append_string(out, &z.id);
        out = msgp::append_string(out, "err");
        out = msgp::append_string(out, &z.error);
        out = msgp::append_string(out, "root");
        out = msgp::append_string(out, &z.root);
        out = msgp::append_string(out, "fnf");
        out = msgp::append_bool(out, z.file_not_found);
        out = msgp::append_string(out, "stat");
        out = msgp::append_uint8(out, z.status);
        out = msgp::append_string(out, "rec");
        out = msgp::append_bool(out, z.recursive);
        out = msgp::append_string(out, "v");
        out = msgp::append_uint8(out, z.data_version);
        Ok(out)
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut n, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "end" => (z.ended, bytes) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["ended"])?,
                "st" => (z.started, bytes) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["started"])?,
                "lh" => (z.last_handout, bytes) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["lastHandout"])?,
                "u" => (z.last_update, bytes) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["lastUpdate"])?,
                "b" => (z.bucket, bytes) = msgp::wrap(msgp::read_string_bytes(bytes), &["bucket"])?,
                "flt" => (z.filter, bytes) = msgp::wrap(msgp::read_string_bytes(bytes), &["filter"])?,
                "id" => (z.id, bytes) = msgp::wrap(msgp::read_string_bytes(bytes), &["id"])?,
                "err" => (z.error, bytes) = msgp::wrap(msgp::read_string_bytes(bytes), &["error"])?,
                "root" => (z.root, bytes) = msgp::wrap(msgp::read_string_bytes(bytes), &["root"])?,
                "fnf" => (z.file_not_found, bytes) = msgp::wrap(msgp::read_bool_bytes(bytes), &["fileNotFound"])?,
                "stat" => (z.status, bytes) = msgp::wrap(msgp::read_uint8_bytes(bytes), &["status"])?,
                "rec" => (z.recursive, bytes) = msgp::wrap(msgp::read_bool_bytes(bytes), &["recursive"])?,
                "v" => (z.data_version, bytes) = msgp::wrap(msgp::read_uint8_bytes(bytes), &["dataVersion"])?,
                _ => bytes = msgp::wrap(msgp::skip(bytes), &[])?,
            }
        }
        Ok(bytes)
    }
}
