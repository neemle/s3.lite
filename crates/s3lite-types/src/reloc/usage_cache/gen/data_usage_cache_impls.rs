use crate::reloc::usage_cache::DataUsageCache;
use crate::reloc::usage_cache::DataUsageEntry;
use crate::prelude::{Error, Result};
use crate::reloc::usage_cache::msgp;
use std::collections::HashMap;
use crate::reloc::msgp_read::{read_field, read_map_fields};
use crate::reloc::usage_cache::r#gen::read_usage::read_string_map;

impl DataUsageCache {
/// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let z = self;
        let mut remaining = bytes;
        remaining = msgp::append_map_header(remaining, 2);
        remaining = msgp::append_string(remaining, "Info");
        remaining = z.info.marshal_msg(remaining);
        remaining = msgp::append_string(remaining, "Cache");
        remaining = msgp::append_map_header(remaining, z.cache.len() as u32);
        for (zv1, zv2) in z.cache.iter() {
            remaining = msgp::append_string(remaining, zv1);
            remaining = zv2.marshal_msg(remaining);
        }
        remaining
    }

/// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        read_map_fields(bytes, |field, bytes| match field {
            "Info" => msgp::wrap(z.info.unmarshal_msg(bytes), &["Info"]),
            "Cache" => read_string_map(&mut z.cache, bytes, "Cache", DataUsageEntry::unmarshal_msg),
            _ => msgp::wrap(msgp::skip(bytes), &[]),
        })
    }
}
