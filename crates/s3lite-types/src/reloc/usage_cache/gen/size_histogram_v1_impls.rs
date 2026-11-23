use crate::reloc::usage_cache::SizeHistogramV1;
use crate::prelude::Result;
use crate::reloc::usage_cache::r#gen::read_usage::read_uint64_array;

impl SizeHistogramV1 {
pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        read_uint64_array(&mut self.0, bytes, "sizeHistogramV1")
    }
}
