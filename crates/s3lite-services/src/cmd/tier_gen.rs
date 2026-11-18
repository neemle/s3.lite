//! PORT OF go-src/cmd/tier_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// MANUAL(msgp_gen): TierConfigMgr: map with Rust type PLRwLock<HashMap<String, crate::admin_types::TierConfig>>

// ===== HAND-PORTED (kept by scripts/msgp_gen.py when it regenerates this file; bodies are 1:1 from the Go *_gen.go) =====

// PORTED(msgp): TierConfigMgr (Go: map of 1, `Tiers map[string]admin_types.TierConfig`; the lock, driver cache and
// last reload time are `msg:"-"`). The Go methods take no lock themselves; the callers (Bytes, Reload) hold it.
/// Reads the map of the tier configurations by tier name.
fn unmarshal_tiers<'a>(bytes: &'a [u8]) -> Result<(HashMap<String, crate::admin_types::TierConfig>, &'a [u8])> {
    let (mut entry_count, mut rest) = msgp::wrap(msgp::read_map_header_bytes(bytes), &["Tiers"])?;
    let mut tiers: HashMap<String, crate::admin_types::TierConfig> = HashMap::new();
    while entry_count > 0 {
        entry_count -= 1;
        let (name, after_key) = msgp::wrap(msgp::read_string_bytes(rest), &["Tiers"])?;
        let mut tier = crate::admin_types::TierConfig::default();
        rest = msgp::wrap(tier.unmarshal_msg(after_key), &["Tiers", &name])?;
        tiers.insert(name, tier);
    }
    Ok((tiers, rest))
}

impl TierConfigMgr {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut out = bytes;
        out = msgp::append_map_header(out, 1);
        out = msgp::append_string(out, "Tiers");
        let tiers = self.tiers.read();
        out = msgp::append_map_header(out, tiers.len() as u32);
        for (k, tier) in tiers.iter() {
            out = msgp::append_string(out, k);
            out = msgp::wrap(tier.marshal_msg(out), &["Tiers", k])?;
        }
        Ok(out)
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
                    let (tiers, rest) = unmarshal_tiers(bytes)?;
                    *self.tiers.write() = tiers;
                    bytes = rest;
                }
                _ => bytes = msgp::wrap(msgp::skip(bytes), &[])?,
            }
        }
        Ok(bytes)
    }
}

// The msgp codecs of admin_types.TierConfig and its parts moved into s3lite-admin-types (crate::admin_types::tier_msgp), next to the types.

#[cfg(test)]
mod tests;
