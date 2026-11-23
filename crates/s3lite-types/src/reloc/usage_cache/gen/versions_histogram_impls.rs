use crate::reloc::usage_cache::VersionsHistogram;
use crate::prelude::{Error, Result};
use crate::reloc::usage_cache::msgp;
use std::collections::HashMap;
use crate::reloc::msgp_read::{read_field, read_map_fields};
use crate::reloc::usage_cache::r#gen::read_usage::read_uint64_array;

impl VersionsHistogram {
pub fn marshal_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut remaining = bytes;
        remaining = msgp::append_array_header(remaining, self.0.len() as u32);
        for zv1 in self.0.iter() {
            remaining = msgp::append_uint64(remaining, (*zv1) as u64);
        }
        remaining
    }

pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        read_uint64_array(&mut self.0, bytes, "versionsHistogram")
    }
}
