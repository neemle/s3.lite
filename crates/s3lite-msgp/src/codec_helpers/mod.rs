//! Combinators the generated codecs (`*_gen.rs`, emitted by `scripts/msgp_gen.py`) are built from.
//!
//! A generated field codec is one expression: the container shapes (arrays, maps, sets, options) and the wire
//! conversions of the leaf types live here, so a generated function stays a few lines long whatever the type.
//! Encoders take the output buffer and return it (`FnMut(Vec<u8>, &T) -> Result<Vec<u8>>`), decoders take the input
//! and the slot to fill and return the remaining input (`FnMut(&[u8], &mut T) -> Result<&[u8]>`), like the primitives.

macro_rules! number {
    ($variant:ident, $wide:ty; $($primitive:ty),*) => {
        $(impl Number for $primitive {
            fn widen(self) -> Wide {
                Wide::$variant(self as $wide)
            }

            fn narrow(wide: Wide) -> Self {
                match wide {
                    Wide::Int(value) => value as $primitive,
                    Wide::Float(value) => value as $primitive,
                }
            }
        })*
    };
}

mod append_read;
mod read_option;
mod from_wire;
mod wide;
mod number;
mod map_slot;
mod set_slot;
mod field_fn;
mod field_decoder;

pub use append_read::{
    append_array_of, append_array_with, append_map_of, append_map_with, append_nil_when,
    append_nil_when_with, append_option_of, append_option_or, append_option_or_with,
    append_option_with, append_set_of, append_set_with, read_array_into, read_fixed_array_into,
    read_map_into, read_mapped_into, read_present_map_into, read_tuple_header, read_value_into,
};
pub use read_option::{
    clear_unless_seen, read_box_into, read_boxed_option_into, read_default_on_nil_into,
    read_map_fields, read_map_fields_masked, read_nilable_into, read_option_into, read_set_into,
    read_shared_option_into, read_some_into,
};
pub use from_wire::FromWire;
pub use wide::Wide;
pub use number::Number;
pub use map_slot::MapSlot;
pub use set_slot::SetSlot;
pub(crate) use field_fn::FieldFn;
pub use field_decoder::FieldDecoder;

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

number!(Int, i128; i8, i16, i32, i64, isize, u8, u16, u32, u64, usize);

number!(Float, f64; f32, f64);
