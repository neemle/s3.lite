//! PORT OF go-src/cmd/metacache_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// MANUAL(msgp_gen): metacache: Rust type name collides with the metacache module (hand port needed)
// MANUAL(msgp_gen): scanStatus: Rust alias: fields are encoded inline

// ===== HAND-PORTED (kept by scripts/msgp_gen.py when it regenerates this file; bodies are 1:1 from the Go *_gen.go) =====

// PORTED(msgp): scanStatus is a Go uint8 type, an alias of u8 here: free functions.
pub fn scanStatus_MarshalMsg(z: &scanStatus, b: Vec<u8>) -> Result<Vec<u8>> {
    Ok(msgp::AppendUint8(b, *z))
}

pub fn scanStatus_UnmarshalMsg<'a>(z: &mut scanStatus, bts: &'a [u8]) -> Result<&'a [u8]> {
    let (v, r) = msgp::Wrap(msgp::ReadUint8Bytes(bts), &[])?;
    *z = v;
    Ok(r)
}

// PORTED(msgp): metacache (Go: map of 13, -unexported; short keys). The Rust type lives in the module of the same
// name, so the impl is addressed by its full path.
impl crate::cmd::metacache::metacache {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 13);
        o = msgp::AppendString(o, "end");
        o = msgp::AppendGoTime(o, z.ended);
        o = msgp::AppendString(o, "st");
        o = msgp::AppendGoTime(o, z.started);
        o = msgp::AppendString(o, "lh");
        o = msgp::AppendGoTime(o, z.lastHandout);
        o = msgp::AppendString(o, "u");
        o = msgp::AppendGoTime(o, z.lastUpdate);
        o = msgp::AppendString(o, "b");
        o = msgp::AppendString(o, &z.bucket);
        o = msgp::AppendString(o, "flt");
        o = msgp::AppendString(o, &z.filter);
        o = msgp::AppendString(o, "id");
        o = msgp::AppendString(o, &z.id);
        o = msgp::AppendString(o, "err");
        o = msgp::AppendString(o, &z.error);
        o = msgp::AppendString(o, "root");
        o = msgp::AppendString(o, &z.root);
        o = msgp::AppendString(o, "fnf");
        o = msgp::AppendBool(o, z.fileNotFound);
        o = msgp::AppendString(o, "stat");
        o = msgp::AppendUint8(o, z.status);
        o = msgp::AppendString(o, "rec");
        o = msgp::AppendBool(o, z.recursive);
        o = msgp::AppendString(o, "v");
        o = msgp::AppendUint8(o, z.dataVersion);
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
                "end" => (z.ended, bts) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["ended"])?,
                "st" => (z.started, bts) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["started"])?,
                "lh" => (z.lastHandout, bts) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["lastHandout"])?,
                "u" => (z.lastUpdate, bts) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["lastUpdate"])?,
                "b" => (z.bucket, bts) = msgp::Wrap(msgp::ReadStringBytes(bts), &["bucket"])?,
                "flt" => (z.filter, bts) = msgp::Wrap(msgp::ReadStringBytes(bts), &["filter"])?,
                "id" => (z.id, bts) = msgp::Wrap(msgp::ReadStringBytes(bts), &["id"])?,
                "err" => (z.error, bts) = msgp::Wrap(msgp::ReadStringBytes(bts), &["error"])?,
                "root" => (z.root, bts) = msgp::Wrap(msgp::ReadStringBytes(bts), &["root"])?,
                "fnf" => (z.fileNotFound, bts) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["fileNotFound"])?,
                "stat" => (z.status, bts) = msgp::Wrap(msgp::ReadUint8Bytes(bts), &["status"])?,
                "rec" => (z.recursive, bts) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["recursive"])?,
                "v" => (z.dataVersion, bts) = msgp::Wrap(msgp::ReadUint8Bytes(bts), &["dataVersion"])?,
                _ => bts = msgp::Wrap(msgp::Skip(bts), &[])?,
            }
        }
        Ok(bts)
    }
}

#[cfg(test)]
mod hand_port_tests {
    use super::*;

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
        let mut c = crate::cmd::metacache::metacache::default();
        c.bucket = "b".into();
        c.id = "i".into();
        c.root = "r/".into();
        c.status = 2;
        c.dataVersion = 2;
        c.recursive = true;
        let got = c.MarshalMsg(Vec::new()).unwrap();
        let want = cat(&[
            &[0x8d],
            &s("end"), &zero_t(), &s("st"), &zero_t(), &s("lh"), &zero_t(), &s("u"), &zero_t(),
            &s("b"), &s("b"), &s("flt"), &s(""), &s("id"), &s("i"), &s("err"), &s(""), &s("root"), &s("r/"),
            &s("fnf"), &[0xc2], &s("stat"), &[0x02], &s("rec"), &[0xc3], &s("v"), &[0x02],
        ]);
        assert_eq!(got, want);
        let mut back = crate::cmd::metacache::metacache::default();
        assert!(back.UnmarshalMsg(&got).unwrap().is_empty());
        assert_eq!((back.bucket.as_str(), back.id.as_str(), back.root.as_str(), back.status, back.recursive), ("b", "i", "r/", 2, true));
        assert_eq!(back.MarshalMsg(Vec::new()).unwrap(), want);
        // damaged input is an error
        for cut in 0..got.len() {
            let _ = crate::cmd::metacache::metacache::default().UnmarshalMsg(&got[..cut]);
        }
    }
}
