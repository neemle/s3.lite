//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/tier_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// MANUAL(msgp_gen): TierConfigMgr: map with Rust type PLRwLock<HashMap<String, admin_types::TierConfig>>

// ===== HAND-PORTED (kept by scripts/msgp_gen.py when it regenerates this file) =====

// PORTED(msgp): TierConfigMgr (Go: map of 1, `Tiers map[string]admin_types.TierConfig`; the lock, driver cache and
// last reload time are `msg:"-"`). The Go methods take no lock themselves; the callers (Bytes, Reload) hold it.
impl TierConfigMgr {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let output = msgp::append_string(msgp::append_map_header(bytes, 1), "Tiers");
        let tiers = self.tiers.read();
        msgp::append_map_of(output, tiers.iter(), |output, name| Ok(msgp::append_string(output, name)), |output, tier| tier.marshal_msg(output))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler. The map is replaced (Go: clear + fill) when the message carries it.
    pub fn unmarshal_msg<'a>(&self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let mut wire = TierConfigsOnWire::default();
        let (rest, seen) = msgp::read_map_fields_masked(&mut wire, bytes, TIER_CONFIGS_FIELDS)?;
        if seen != 0 {
            *self.tiers.write() = wire.tiers;
        }
        Ok(rest)
    }
}

/// The message of a manager: the tier configurations by tier name.
#[derive(Default)]
struct TierConfigsOnWire {
    tiers: HashMap<String, crate::admin_types::TierConfig>,
}

impl TierConfigsOnWire {
    fn decode_tiers<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let read_tiers = msgp::read_map_into(
            bytes,
            &mut self.tiers,
            |bytes, name| msgp::read_value_into(bytes, name, msgp::read_string_bytes),
            |bytes, tier| tier.unmarshal_msg(bytes),
        );
        msgp::wrap(read_tiers, &["Tiers"])
    }
}

const TIER_CONFIGS_FIELDS: &[msgp::FieldDecoder<TierConfigsOnWire>] = &[msgp::FieldDecoder { name: "Tiers", bit: 0x1, decode: TierConfigsOnWire::decode_tiers }];

#[cfg(test)]
mod tests;
