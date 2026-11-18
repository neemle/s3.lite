//! PORT OF go-src/cmd/tier_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// MANUAL(msgp_gen): TierConfigMgr: map with Rust type PLRwLock<HashMap<String, crate::admin_types::TierConfig>>

// ===== HAND-PORTED (kept by scripts/msgp_gen.py when it regenerates this file; bodies are 1:1 from the Go *_gen.go) =====

// PORTED(msgp): TierConfigMgr (Go: map of 1, `Tiers map[string]admin_types.TierConfig`; the lock, driver cache and
// last reload time are `msg:"-"`). The Go methods take no lock themselves; the callers (Bytes, Reload) hold it.
impl TierConfigMgr {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = bytes;
        o = msgp::append_map_header(o, 1);
        o = msgp::append_string(o, "Tiers");
        let tiers = self.tiers.read();
        o = msgp::append_map_header(o, tiers.len() as u32);
        for (k, v) in tiers.iter() {
            o = msgp::append_string(o, k);
            o = msgp::wrap(v.marshal_msg(o), &["Tiers", k])?;
        }
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler. The map is replaced (Go: clear + fill).
    pub fn unmarshal_msg<'a>(&self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let (mut n, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "Tiers" => {
                    let (mut m, mut r) = msgp::wrap(msgp::read_map_header_bytes(bytes), &["Tiers"])?;
                    let mut out: HashMap<String, crate::admin_types::TierConfig> = HashMap::new();
                    while m > 0 {
                        m -= 1;
                        let (k, r2) = msgp::wrap(msgp::read_string_bytes(r), &["Tiers"])?;
                        let mut v = crate::admin_types::TierConfig::default();
                        r = msgp::wrap(v.unmarshal_msg(r2), &["Tiers", &k])?;
                        out.insert(k, v);
                    }
                    *self.tiers.write() = out;
                    bytes = r;
                }
                _ => bytes = msgp::wrap(msgp::skip(bytes), &[])?,
            }
        }
        Ok(bytes)
    }
}

// The msgp codecs of admin_types.TierConfig and its parts moved into s3lite-admin-types (crate::admin_types::tier_msgp), next to the types.
