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
use crate::codec_helpers::wide::Wide;

/// A primitive number a wire reader produces or a Rust field holds; the conversion between two of them is `as`.
pub trait Number: Copy {
    fn widen(self) -> Wide;
    fn narrow(wide: Wide) -> Self;
}
