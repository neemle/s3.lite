use s3lite_grid::internal::grid::*;

// A payload that can be read but never written.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Unwritable;

impl RoundTripper for Unwritable {
    fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> anyhow::Result<&'a [u8]> {
        Ok(bytes)
    }
    fn marshal_msg(&self, _bytes: Vec<u8>) -> anyhow::Result<Vec<u8>> {
        Err(anyhow::anyhow!("cannot be written"))
    }
    fn msgsize(&self) -> usize {
        0
    }
}
