use s3lite_grid::internal::grid::*;
use s3lite_ctx::Ctx;
use s3lite_testkit::catch_panic;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// A type with a hand written msgp codec as inherent methods (what the generated `*_gen.rs` files provide).
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct MsgpPayload {
    pub(super) flag: bool,
}

impl MsgpPayload {
pub(super) fn marshal_msg(&self, mut bytes: Vec<u8>) -> anyhow::Result<Vec<u8>> {
        bytes.push(0x81); // fixmap(1)
        bytes.push(0xa4); // fixstr(4)
        bytes.extend_from_slice(b"flag");
        bytes.push(if self.flag { 0xc3 } else { 0xc2 });
        Ok(bytes)
    }

pub(super) fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> anyhow::Result<&'a [u8]> {
        if bytes.len() < 7 || bytes[0] != 0x81 || bytes[1] != 0xa4 || &bytes[2..6] != b"flag" {
            anyhow::bail!("bad MsgpPayload header");
        }
        self.flag = match bytes[6] {
            0xc2 => false,
            0xc3 => true,
            x => anyhow::bail!("bad bool marker {x:#x}"),
        };
        Ok(&bytes[7..])
    }
}
