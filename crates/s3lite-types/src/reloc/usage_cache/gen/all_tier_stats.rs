use crate::reloc::usage_cache::AllTierStats;
use crate::reloc::usage_cache::TierStats;
use crate::prelude::{Error, Result};
use crate::reloc::usage_cache::msgp;
use std::collections::HashMap;
use crate::reloc::msgp_read::{read_field, read_map_fields};
use crate::reloc::usage_cache::r#gen::read_usage::read_string_map;

impl AllTierStats {
/// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let z = self;
        let mut remaining = bytes;
        remaining = msgp::append_map_header(remaining, 1);
        remaining = msgp::append_string(remaining, "ts");
        remaining = msgp::append_map_header(remaining, z.tiers.len() as u32);
        for (zv1, zv2) in z.tiers.iter() {
            remaining = msgp::append_string(remaining, zv1);
            remaining = zv2.marshal_msg(remaining);
        }
        remaining
    }

/// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        read_map_fields(bytes, |field, bytes| match field {
            "ts" => read_string_map(&mut z.tiers, bytes, "Tiers", TierStats::unmarshal_msg),
            _ => msgp::wrap(msgp::skip(bytes), &[]),
        })
    }
}
