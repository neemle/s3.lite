use s3lite_grid::internal::grid::*;
use s3lite_msgp as msgp;
use s3lite_ctx::Ctx;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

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
