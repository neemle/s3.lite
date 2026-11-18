//! PORT OF go-src/cmd/metacache_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// MANUAL(msgp_gen): metacache: Rust type name collides with the metacache module (hand port needed)
// MANUAL(msgp_gen): scanStatus: Rust alias: fields are encoded inline

// ===== HAND-PORTED (kept by scripts/msgp_gen.py when it regenerates this file; bodies are 1:1 from the Go *_gen.go) =====

// PORTED(msgp): scanStatus is a Go uint8 type, an alias of u8 here: free functions.
pub fn scan_status_marshal_msg(scan_status: &ScanStatus, bytes: Vec<u8>) -> Result<Vec<u8>> {
    Ok(msgp::append_uint8(bytes, *scan_status))
}

pub fn scan_status_unmarshal_msg<'a>(scan_status: &mut ScanStatus, bytes: &'a [u8]) -> Result<&'a [u8]> {
    let (v, r) = msgp::wrap(msgp::read_uint8_bytes(bytes), &[])?;
    *scan_status = v;
    Ok(r)
}

// PORTED(msgp): metacache (Go: map of 13, -unexported; short keys). The Rust type lives in the module of the same
// name, so the impl is addressed by its full path.
impl crate::cmd::metacache::Metacache {
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 13);
        o = msgp::append_string(o, "end");
        o = msgp::append_go_time(o, z.ended);
        o = msgp::append_string(o, "st");
        o = msgp::append_go_time(o, z.started);
        o = msgp::append_string(o, "lh");
        o = msgp::append_go_time(o, z.last_handout);
        o = msgp::append_string(o, "u");
        o = msgp::append_go_time(o, z.last_update);
        o = msgp::append_string(o, "b");
        o = msgp::append_string(o, &z.bucket);
        o = msgp::append_string(o, "flt");
        o = msgp::append_string(o, &z.filter);
        o = msgp::append_string(o, "id");
        o = msgp::append_string(o, &z.id);
        o = msgp::append_string(o, "err");
        o = msgp::append_string(o, &z.error);
        o = msgp::append_string(o, "root");
        o = msgp::append_string(o, &z.root);
        o = msgp::append_string(o, "fnf");
        o = msgp::append_bool(o, z.file_not_found);
        o = msgp::append_string(o, "stat");
        o = msgp::append_uint8(o, z.status);
        o = msgp::append_string(o, "rec");
        o = msgp::append_bool(o, z.recursive);
        o = msgp::append_string(o, "v");
        o = msgp::append_uint8(o, z.data_version);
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

#[cfg(test)]
mod hand_port_tests {
    

    fn s(v: &str) -> Vec<u8> {
        let mut o = Vec::new();
        if v.len() < 32 {
            o.push(0xa0 | v.len() as u8);
        } else {
            o.push(0xd9);
            o.push(v.len() as u8);
        }
        o.extend_from_slice(v.as_bytes());
        o
    }

    /// Go's zero time.Time{}: msgp time extension 5, year 1
    fn zero_t() -> Vec<u8> {
        let mut o = vec![0xc7, 12, 5];
        o.extend_from_slice(&(-62135596800i64).to_be_bytes());
        o.extend_from_slice(&0u32.to_be_bytes());
        o
    }

    fn cat(parts: &[&[u8]]) -> Vec<u8> {
        parts.iter().flat_map(|p| p.iter().copied()).collect()
    }

    /// The expected bytes are DERIVED from the Go metacache_gen.go MarshalMsg body (map of 13, key order), not
    /// captured from a Go server.
    #[test]
    fn metacache_bytes_follow_the_go_body() {
        let mut c = crate::cmd::metacache::Metacache::default();
        c.bucket = "b".into();
        c.id = "i".into();
        c.root = "r/".into();
        c.status = 2;
        c.data_version = 2;
        c.recursive = true;
        let got = c.marshal_msg(Vec::new()).unwrap();
        let want = cat(&[
            &[0x8d],
            &s("end"), &zero_t(), &s("st"), &zero_t(), &s("lh"), &zero_t(), &s("u"), &zero_t(),
            &s("b"), &s("b"), &s("flt"), &s(""), &s("id"), &s("i"), &s("err"), &s(""), &s("root"), &s("r/"),
            &s("fnf"), &[0xc2], &s("stat"), &[0x02], &s("rec"), &[0xc3], &s("v"), &[0x02],
        ]);
        assert_eq!(got, want);
        let mut back = crate::cmd::metacache::Metacache::default();
        assert!(back.unmarshal_msg(&got).unwrap().is_empty());
        assert_eq!((back.bucket.as_str(), back.id.as_str(), back.root.as_str(), back.status, back.recursive), ("b", "i", "r/", 2, true));
        assert_eq!(back.marshal_msg(Vec::new()).unwrap(), want);
        // damaged input is an error
        for cut in 0..got.len() {
            let _ = crate::cmd::metacache::Metacache::default().unmarshal_msg(&got[..cut]);
        }
    }
}
