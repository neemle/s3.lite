//! The combinators of `codec_helpers.rs` the generated codecs are built from: containers, options, wire conversions and
//! the field table of a map codec, each round-tripped through the byte primitives, checked on the bytes it writes, and
//! checked to fail the way it should on a failing item or a truncated input.

// ---- wire conversions ----

macro_rules! numbers_convert {
    ($($name:ident: $primitive:ty),*) => {$(
        fn $name() {
            assert_eq!(<$primitive as FromWire<i64>>::from_wire(5), 5 as $primitive);
            assert_eq!(<$primitive as FromWire<f64>>::from_wire(5.0), 5 as $primitive);
            assert_eq!(<$primitive as Number>::narrow(Wide::Int(7)), 7 as $primitive);
            assert!(matches!(<$primitive as Number>::widen(7 as $primitive), Wide::Int(7) | Wide::Float(_)));
        }
    )*};
}

mod header_map;
mod assert_value;
mod sample;
mod constants;

use header_map::{array_of_one_number, decode_number, decode_text, decode_texts, encode_text, nil, text};
use sample::{Sample};
use constants::{SAMPLE_FIELDS};

use s3lite_msgp as msgp;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use anyhow::{Result, anyhow};
use indexmap::IndexMap;
use s3lite_msgp::{FromWire, Number, Wide};
use s3lite_time::Timestamp;

numbers_convert!(
    convert_i8: i8, convert_i16: i16, convert_i32: i32, convert_i64: i64, convert_isize: isize, convert_u8: u8,
    convert_u16: u16, convert_u32: u32, convert_u64: u64, convert_usize: usize, convert_f32: f32, convert_f64: f64
);
