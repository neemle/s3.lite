//! PORT OF go-src/cmd/tier_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// MANUAL(msgp_gen): TierConfigMgr: map with Rust type PLRwLock<HashMap<String, crate::madmin::TierConfig>>

// ===== HAND-PORTED (kept by scripts/msgp_gen.py when it regenerates this file; bodies are 1:1 from the Go *_gen.go) =====

// PORTED(msgp): TierConfigMgr (Go: map of 1, `Tiers map[string]madmin.TierConfig`; the lock, driver cache and
// last reload time are `msg:"-"`). The Go methods take no lock themselves; the callers (Bytes, Reload) hold it.
impl TierConfigMgr {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = b;
        o = msgp::AppendMapHeader(o, 1);
        o = msgp::AppendString(o, "Tiers");
        let tiers = self.Tiers.read();
        o = msgp::AppendMapHeader(o, tiers.len() as u32);
        for (k, v) in tiers.iter() {
            o = msgp::AppendString(o, k);
            o = msgp::Wrap(v.MarshalMsg(o), &["Tiers", k])?;
        }
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler. The map is replaced (Go: clear + fill).
    pub fn UnmarshalMsg<'a>(&self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let (mut n, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "Tiers" => {
                    let (mut m, mut r) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &["Tiers"])?;
                    let mut out: HashMap<String, crate::madmin::TierConfig> = HashMap::new();
                    while m > 0 {
                        m -= 1;
                        let (k, r2) = msgp::Wrap(msgp::ReadStringBytes(r), &["Tiers"])?;
                        let mut v = crate::madmin::TierConfig::default();
                        r = msgp::Wrap(v.UnmarshalMsg(r2), &["Tiers", &k])?;
                        out.insert(k, v);
                    }
                    *self.Tiers.write() = out;
                    bts = r;
                }
                _ => bts = msgp::Wrap(msgp::Skip(bts), &[])?,
            }
        }
        Ok(bts)
    }
}

// The msgp codecs of madmin.TierConfig and its parts moved into s3lite-madmin (crate::madmin::tier_msgp), next to the types.
