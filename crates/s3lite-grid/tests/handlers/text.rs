use s3lite_grid::internal::grid::*;
use s3lite_msgp as msgp;
use s3lite_ctx::Ctx;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

// A payload that is one msgp string.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Text(pub(super) String);

impl RoundTripper for Text {
    fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> anyhow::Result<&'a [u8]> {
        let (text, rest) = msgp::read_string_bytes(bytes)?;
        self.0 = text;
        Ok(rest)
    }
    fn marshal_msg(&self, bytes: Vec<u8>) -> anyhow::Result<Vec<u8>> {
        Ok(msgp::append_string(bytes, &self.0))
    }
    fn msgsize(&self) -> usize {
        self.0.len() + 5
    }
}
