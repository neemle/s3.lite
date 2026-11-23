use crate::reloc::usage_cache::AllTierStats;
use crate::reloc::usage_cache::DataUsageEntry;
use crate::prelude::{Error, Result};
use crate::reloc::usage_cache::msgp;
use std::collections::HashMap;
use crate::reloc::msgp_read::{read_field, read_map_fields};
use crate::reloc::usage_cache::r#gen::read_usage::read_children;

impl DataUsageEntry {
/// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let z = self;
        let mut remaining = bytes;
        // "ats" is omitted while there are no tier statistics
        remaining = msgp::append_map_header(remaining, if z.all_tier_stats.is_some() { 9 } else { 8 });
        remaining = z.marshal_counters(remaining);
        if let Some(tier_stats) = z.all_tier_stats.as_ref() {
            remaining = msgp::append_string(remaining, "ats");
            remaining = tier_stats.marshal_msg(remaining);
        }
        remaining = msgp::append_string(remaining, "c");
        remaining = msgp::append_bool(remaining, *(&z.compacted));
        remaining
    }

/// The map entries "ch" .. "vh" (everything in front of the optional "ats").
    fn marshal_counters(&self, bytes: Vec<u8>) -> Vec<u8> {
        let z = self;
        let mut remaining = bytes;
        remaining = msgp::append_string(remaining, "ch");
        remaining = msgp::append_array_header(remaining, z.children.len() as u32);
        for zv1 in z.children.iter() {
            remaining = msgp::append_string(remaining, zv1);
        }
        remaining = msgp::append_string(remaining, "sz");
        remaining = msgp::append_int64(remaining, (*(&z.size)) as i64);
        remaining = msgp::append_string(remaining, "os");
        remaining = msgp::append_uint64(remaining, (*(&z.objects)) as u64);
        remaining = msgp::append_string(remaining, "vs");
        remaining = msgp::append_uint64(remaining, (*(&z.versions)) as u64);
        remaining = msgp::append_string(remaining, "dms");
        remaining = msgp::append_uint64(remaining, (*(&z.delete_markers)) as u64);
        remaining = msgp::append_string(remaining, "szs");
        remaining = z.obj_sizes.marshal_msg(remaining);
        remaining = msgp::append_string(remaining, "vh");
        remaining = z.obj_versions.marshal_msg(remaining);
        remaining
    }

/// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let mut seen_all_tier_stats = false;
        let bytes = read_map_fields(bytes, |field, bytes| match field {
            "ch" => read_children(&mut z.children, bytes),
            "sz" => read_field(bytes, &["Size"], msgp::read_int64_bytes, |value| z.size = value as _),
            "os" => read_field(bytes, &["Objects"], msgp::read_uint64_bytes, |value| z.objects = value as _),
            "vs" => read_field(bytes, &["Versions"], msgp::read_uint64_bytes, |version| z.versions = version as _),
            "dms" => read_field(bytes, &["DeleteMarkers"], msgp::read_uint64_bytes, |value| z.delete_markers = value as _),
            "szs" => msgp::wrap(z.obj_sizes.unmarshal_msg(bytes), &["ObjSizes"]),
            "vh" => msgp::wrap(z.obj_versions.unmarshal_msg(bytes), &["ObjVersions"]),
            "ats" => {
                seen_all_tier_stats = true;
                msgp::read_opt_box(bytes, &mut z.all_tier_stats, &["AllTierStats"], AllTierStats::unmarshal_msg)
            }
            "c" => read_field(bytes, &["Compacted"], msgp::read_bool_bytes, |value| z.compacted = value),
            _ => msgp::wrap(msgp::skip(bytes), &[]),
        })?;
        // Clear omitted fields.
        if !seen_all_tier_stats {
            z.all_tier_stats = Default::default();
        }
        Ok(bytes)
    }
}
