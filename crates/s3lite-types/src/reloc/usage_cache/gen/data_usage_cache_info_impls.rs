use crate::reloc::usage_cache::DataUsageCacheInfo;
use crate::prelude::{Error, Result};
use crate::reloc::usage_cache::msgp;
use std::collections::HashMap;
use crate::reloc::msgp_read::{read_field, read_map_fields};

impl DataUsageCacheInfo {
/// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let z = self;
        let mut remaining = bytes;
        remaining = msgp::append_map_header(remaining, 4);
        remaining = msgp::append_string(remaining, "Name");
        remaining = msgp::append_string(remaining, &z.name);
        remaining = msgp::append_string(remaining, "NextCycle");
        remaining = msgp::append_uint32(remaining, (*(&z.next_cycle)) as u32);
        remaining = msgp::append_string(remaining, "LastUpdate");
        remaining = msgp::append_go_time(remaining, (*(&z.last_update)).clone());
        remaining = msgp::append_string(remaining, "SkipHealing");
        remaining = msgp::append_bool(remaining, *(&z.skip_healing));
        remaining
    }

/// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        read_map_fields(bytes, |field, bytes| match field {
            "Name" => read_field(bytes, &["Name"], msgp::read_string_bytes, |value| z.name = value.into()),
            "NextCycle" => read_field(bytes, &["NextCycle"], msgp::read_uint32_bytes, |value| z.next_cycle = value as _),
            "LastUpdate" => read_field(bytes, &["LastUpdate"], msgp::read_go_time_bytes, |value| z.last_update = value),
            "SkipHealing" => read_field(bytes, &["SkipHealing"], msgp::read_bool_bytes, |value| z.skip_healing = value),
            _ => msgp::wrap(msgp::skip(bytes), &[]),
        })
    }
}
