use crate::reloc::usage_cache::DataUsageEntryV7;
use crate::prelude::{Error, Result};
use crate::reloc::usage_cache::msgp;
use std::collections::HashMap;
use crate::reloc::msgp_read::{read_field, read_map_fields};
use crate::reloc::usage_cache::r#gen::read_usage::usage_read_children;

impl DataUsageEntryV7 {
pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        read_map_fields(bytes, |field, bytes| match field {
            "ch" => usage_read_children(bytes).map(|(value, rest)| {
                z.children = value;
                rest
            }),
            "sz" => read_field(bytes, &["Size"], msgp::read_int64_bytes, |value| z.size = value),
            "os" => read_field(bytes, &["Objects"], msgp::read_uint64_bytes, |value| z.objects = value),
            "vs" => read_field(bytes, &["Versions"], msgp::read_uint64_bytes, |version| z.versions = version),
            "szs" => msgp::wrap(z.obj_sizes.unmarshal_msg(bytes), &["ObjSizes"]),
            "c" => read_field(bytes, &["Compacted"], msgp::read_bool_bytes, |value| z.compacted = value),
            // "dms", "vh" and "ats" are not migrated (see DataUsageEntryV7)
            _ => msgp::wrap(msgp::skip(bytes), &[]),
        })
    }
}
