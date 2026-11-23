use s3lite_msgp as msgp;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use anyhow::{Result, anyhow};
use indexmap::IndexMap;
use s3lite_msgp::{FromWire, Number, Wide};
use s3lite_time::Timestamp;
use crate::header_map::{decode_number, decode_text};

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
