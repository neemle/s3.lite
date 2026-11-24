use anyhow::Result;
use crate::codec_helpers_tests::header_map::{decode_number, decode_text};

// ---- messages decoded field by field ----

#[derive(Default)]
pub(super) struct Sample {
    pub(super) name: String,
    pub(super) size: i64,
    pub(super) note: String,
}

impl Sample {
pub(super) fn decode_name<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        decode_text(bytes, &mut self.name)
    }

pub(super) fn decode_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        decode_number(bytes, &mut self.size)
    }

pub(super) fn decode_note<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        decode_text(bytes, &mut self.note)
    }
}
