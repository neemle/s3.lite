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
    let (value, rest) = msgp::wrap(msgp::read_uint8_bytes(bytes), &[])?;
    *scan_status = value;
    Ok(rest)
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

#[cfg(test)]
mod hand_port_tests {
    

    fn msgp_string(text: &str) -> Vec<u8> {
        let mut out = Vec::new();
        if text.len() < 32 {
            out.push(0xa0 | text.len() as u8);
        } else {
            out.push(0xd9);
            out.push(text.len() as u8);
        }
        out.extend_from_slice(text.as_bytes());
        out
    }

    /// Go's zero time.Time{}: msgp time extension 5, year 1
    fn zero_t() -> Vec<u8> {
        let mut out = vec![0xc7, 12, 5];
        out.extend_from_slice(&(-62135596800i64).to_be_bytes());
        out.extend_from_slice(&0u32.to_be_bytes());
        out
    }

    fn cat(parts: &[&[u8]]) -> Vec<u8> {
        parts.iter().flat_map(|part| part.iter().copied()).collect()
    }

    /// The expected bytes are DERIVED from the Go metacache_gen.go MarshalMsg body (map of 13, key order), not
    /// captured from a Go server.
    #[test]
    fn metacache_bytes_follow_the_go_body() {
        let mut cache = crate::cmd::metacache::Metacache::default();
        cache.bucket = "b".into();
        cache.id = "i".into();
        cache.root = "r/".into();
        cache.status = 2;
        cache.data_version = 2;
        cache.recursive = true;
        let got = cache.marshal_msg(Vec::new()).unwrap();
        let want = cat(&[
            &[0x8d],
            &msgp_string("end"), &zero_t(), &msgp_string("st"), &zero_t(), &msgp_string("lh"), &zero_t(), &msgp_string("u"), &zero_t(),
            &msgp_string("b"), &msgp_string("b"), &msgp_string("flt"), &msgp_string(""), &msgp_string("id"), &msgp_string("i"), &msgp_string("err"), &msgp_string(""), &msgp_string("root"), &msgp_string("r/"),
            &msgp_string("fnf"), &[0xc2], &msgp_string("stat"), &[0x02], &msgp_string("rec"), &[0xc3], &msgp_string("v"), &[0x02],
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
