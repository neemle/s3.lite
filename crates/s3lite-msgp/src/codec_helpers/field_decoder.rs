use crate::append::{append_array_header, append_map_header, append_nil};
use crate::error::ArrayError;
use crate::go::Nilable;
use crate::read::{
    is_nil, read_array_header_bytes, read_map_header_bytes, read_map_key_zc, read_nil_bytes, skip,
    unsafe_string,
};
use anyhow::{Error, Result};
use indexmap::IndexMap;
use s3lite_time::Timestamp;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::{BuildHasher, Hash};
use std::sync::Arc;
use crate::codec_helpers::field_fn::FieldFn;

/// One entry of the field table of a generated map codec: the wire name, the bit that marks an `omitempty` field as seen
/// (0 for a field no clearing needs), and the decoder of the field.
pub struct FieldDecoder<T> {
    pub name: &'static str,
    pub bit: u32,
    pub decode: FieldFn<T>,
}
