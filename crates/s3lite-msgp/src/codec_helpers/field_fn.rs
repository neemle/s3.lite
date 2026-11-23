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

// ---- messages decoded field by field ----

/// Decoder of one field of a message of type `T`: reads the field value into `target` and returns the rest.
pub(crate) type FieldFn<T> = for<'a> fn(&mut T, &'a [u8]) -> Result<&'a [u8]>;
