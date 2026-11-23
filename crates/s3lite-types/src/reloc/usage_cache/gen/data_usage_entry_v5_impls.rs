use crate::reloc::usage_cache::DataUsageEntryV5;
use crate::prelude::{Error, Result};
use crate::reloc::usage_cache::msgp;
use std::collections::HashMap;
use crate::reloc::msgp_read::{read_field, read_map_fields};
use crate::reloc::usage_cache::r#gen::read_usage::{usage_read_children, usage_tuple_header};

impl DataUsageEntryV5 {
pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let mut bytes = usage_tuple_header(bytes, 6)?;
        (z.children, bytes) = usage_read_children(bytes)?;
        (z.size, bytes) = msgp::wrap(msgp::read_int64_bytes(bytes), &["Size"])?;
        (z.objects, bytes) = msgp::wrap(msgp::read_uint64_bytes(bytes), &["Objects"])?;
        (z.versions, bytes) = msgp::wrap(msgp::read_uint64_bytes(bytes), &["Versions"])?;
        bytes = msgp::wrap(z.obj_sizes.unmarshal_msg(bytes), &["ObjSizes"])?;
        (z.compacted, bytes) = msgp::wrap(msgp::read_bool_bytes(bytes), &["Compacted"])?;
        Ok(bytes)
    }
}
