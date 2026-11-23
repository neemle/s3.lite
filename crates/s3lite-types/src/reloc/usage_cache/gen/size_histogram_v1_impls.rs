use crate::reloc::usage_cache::SizeHistogramV1;
use crate::prelude::{Error, Result};
use crate::reloc::usage_cache::msgp;
use std::collections::HashMap;
use crate::reloc::msgp_read::{read_field, read_map_fields};
use crate::reloc::usage_cache::r#gen::read_usage::read_uint64_array;

impl SizeHistogramV1 {
pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        read_uint64_array(&mut self.0, bytes, "sizeHistogramV1")
    }
}
