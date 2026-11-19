//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/tier-last-day-stats_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl DailyAllTierStats {
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let output = bytes;
        msgp::append_map_of(output, self.0.iter(), |output, key| Ok(msgp::append_string(output, key)), |output, value| value.marshal_msg(output))
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_map_into(bytes, &mut self.0, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes), |bytes, slot| slot.unmarshal_msg(bytes)), &["DailyAllTierStats"])
    }
}

impl LastDayTierStats {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 2);
        output = msgp::append_string(output, "Bins");
        output = msgp::append_array_of(output, self.bins.iter(), |output, item| Ok(item.marshal_msg(output)))?;
        output = msgp::append_string(output, "UpdatedAt");
        output = msgp::append_go_time(output, self.updated_at.clone());
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, LAST_DAY_TIER_STATS_FIELDS)
    }

    fn decode_field_bins<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_fixed_array_into(bytes, &mut self.bins[..], |bytes, slot| slot.unmarshal_msg(bytes)), &["Bins"])
    }

    fn decode_field_updated_at<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.updated_at, msgp::read_go_time_bytes), &["UpdatedAt"])
    }
}

const LAST_DAY_TIER_STATS_FIELDS: &[msgp::FieldDecoder<LastDayTierStats>] = &[
    msgp::FieldDecoder { name: "Bins", bit: 0, decode: LastDayTierStats::decode_field_bins },
    msgp::FieldDecoder { name: "UpdatedAt", bit: 0, decode: LastDayTierStats::decode_field_updated_at },
];

#[cfg(test)]
mod tests;
