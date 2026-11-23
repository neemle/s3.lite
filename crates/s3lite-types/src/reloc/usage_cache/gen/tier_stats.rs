use crate::reloc::usage_cache::TierStats;
use crate::prelude::{Error, Result};
use crate::reloc::usage_cache::msgp;
use std::collections::HashMap;
use crate::reloc::msgp_read::{read_field, read_map_fields};

impl TierStats {
/// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let z = self;
        let mut remaining = bytes;
        remaining = msgp::append_map_header(remaining, 3);
        remaining = msgp::append_string(remaining, "ts");
        remaining = msgp::append_uint64(remaining, (*(&z.total_size)) as u64);
        remaining = msgp::append_string(remaining, "nv");
        remaining = msgp::append_int(remaining, (*(&z.num_versions)) as i64);
        remaining = msgp::append_string(remaining, "no");
        remaining = msgp::append_int(remaining, (*(&z.num_objects)) as i64);
        remaining
    }

/// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        read_map_fields(bytes, |field, bytes| match field {
            "ts" => read_field(bytes, &["TotalSize"], msgp::read_uint64_bytes, |value| z.total_size = value as _),
            "nv" => read_field(bytes, &["NumVersions"], msgp::read_int_bytes, |version| z.num_versions = version as _),
            "no" => read_field(bytes, &["NumObjects"], msgp::read_int_bytes, |value| z.num_objects = value as _),
            _ => msgp::wrap(msgp::skip(bytes), &[]),
        })
    }
}
