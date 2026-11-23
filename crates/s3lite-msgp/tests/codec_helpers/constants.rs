use s3lite_msgp as msgp;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use anyhow::{Result, anyhow};
use indexmap::IndexMap;
use s3lite_msgp::{FromWire, Number, Wide};
use s3lite_time::Timestamp;
use crate::sample::Sample;

pub(super) const SAMPLE_FIELDS: &[msgp::FieldDecoder<Sample>] = &[
    msgp::FieldDecoder { name: "Name", bit: 0, decode: Sample::decode_name },
    msgp::FieldDecoder { name: "Size", bit: 0, decode: Sample::decode_size },
    msgp::FieldDecoder { name: "Note", bit: 0x1, decode: Sample::decode_note },
];
