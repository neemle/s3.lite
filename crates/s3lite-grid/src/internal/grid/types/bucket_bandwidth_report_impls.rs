use crate::prelude::Result;
use crate::internal::grid::handlers::RoundTripper;
use crate::internal::grid::types::bytes_msgp::{msgp_read_map_header_bytes, msgp_skip_value};

impl RoundTripper for crate::internal::bucket::bandwidth::BucketBandwidthReport {
    fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let (n, mut rest) = msgp_read_map_header_bytes(bytes)?;
        for _ in 0..n * 2 {
            rest = msgp_skip_value(rest)?;
        }
        Ok(rest)
    }
    fn marshal_msg(&self, mut bytes: Vec<u8>) -> Result<Vec<u8>> {
        bytes.push(0x80);
        Ok(bytes)
    }
    fn msgsize(&self) -> usize {
        1
    }
}
