//! The combinators of `codec_helpers.rs` the generated codecs are built from: containers, options, wire conversions and
//! the field table of a map codec, each round-tripped through the byte primitives, checked on the bytes it writes, and
//! checked to fail the way it should on a failing item or a truncated input.
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use anyhow::{anyhow, Result};
use indexmap::IndexMap;
use s3lite_msgp as msgp;
use s3lite_msgp::{FromWire, Number, Wide};
use s3lite_time::Timestamp;

/// The text "poison" is refused: one encoder type covers the success and the failure of every container encoder.
fn encode_text(output: Vec<u8>, text: &String) -> Result<Vec<u8>> {
    if text == "poison" {
        return Err(anyhow!("refused"));
    }
    Ok(msgp::append_string(output, text))
}

/// The number -1 is refused.
fn encode_number(output: Vec<u8>, number: &i64) -> Result<Vec<u8>> {
    if *number == -1 {
        return Err(anyhow!("refused"));
    }
    Ok(msgp::append_int64(output, *number))
}

fn decode_text<'a>(bytes: &'a [u8], slot: &mut String) -> Result<&'a [u8]> {
    msgp::read_value_into(bytes, slot, msgp::read_string_bytes)
}

fn decode_number<'a>(bytes: &'a [u8], slot: &mut i64) -> Result<&'a [u8]> {
    msgp::read_value_into(bytes, slot, msgp::read_int64_bytes)
}

fn decode_texts<'a>(bytes: &'a [u8], slot: &mut Vec<String>) -> Result<&'a [u8]> {
    msgp::read_array_into(bytes, slot, decode_text)
}

fn text(value: &str) -> Vec<u8> {
    msgp::append_string(Vec::new(), value)
}

fn nil() -> Vec<u8> {
    msgp::append_nil(Vec::new())
}

/// An array of one integer: every text decoder fails on it, every number decoder reads it.
fn array_of_one_number() -> Vec<u8> {
    msgp::append_array_of(Vec::new(), [1_i64].iter(), encode_number).unwrap()
}

fn encode_true(output: Vec<u8>) -> Result<Vec<u8>> {
    Ok(msgp::append_bool(output, true))
}

fn words() -> Vec<String> {
    vec!["a".to_string(), "bc".to_string()]
}

// ---- arrays ----

#[test]
fn an_array_is_a_header_and_its_items() {
    let bytes = msgp::append_array_of(Vec::new(), words().iter(), encode_text).unwrap();
    assert_eq!(bytes, [0x92, 0xa1, b'a', 0xa2, b'b', b'c']);
    let mut back: Vec<String> = vec!["stale".to_string()];
    let rest = msgp::read_array_into(&bytes, &mut back, decode_text).unwrap();
    assert!(rest.is_empty());
    assert_eq!(back, words());
}

#[test]
fn an_array_fails_on_a_failing_item_and_on_a_bad_header() {
    assert!(msgp::append_array_of(Vec::new(), ["poison".to_string()].iter(), encode_text).is_err());
    assert!(msgp::append_array_of(Vec::new(), [-1_i64].iter(), encode_number).is_err());
    let mut back: Vec<String> = Vec::new();
    assert!(msgp::read_array_into(&array_of_one_number(), &mut back, decode_text).is_err());
    assert!(msgp::read_array_into(&text("not an array"), &mut back, decode_text).is_err());
}

#[test]
fn a_fixed_array_needs_exactly_its_length() {
    let bytes = msgp::append_array_of(Vec::new(), [1_i64, 2, 3].iter(), encode_number).unwrap();
    let mut numbers = [0_i64; 3];
    assert!(msgp::read_fixed_array_into(&bytes, &mut numbers, decode_number).unwrap().is_empty());
    assert_eq!(numbers, [1, 2, 3]);
    let mut short = [0_i64; 2];
    assert!(msgp::read_fixed_array_into(&bytes, &mut short, decode_number).is_err());
    let mut texts = [0_i64; 1];
    assert!(msgp::read_fixed_array_into(&text("x"), &mut texts, decode_number).is_err());
    assert!(msgp::read_fixed_array_into(&msgp::append_array_of(Vec::new(), ["a".to_string()].iter(), encode_text).unwrap(), &mut texts, decode_number).is_err());
}

#[test]
fn a_tuple_header_must_match_the_field_count() {
    let mut bytes = msgp::append_array_header(Vec::new(), 2);
    bytes.extend(nil());
    bytes.extend(nil());
    assert_eq!(msgp::read_tuple_header(&bytes, 2).unwrap().len(), 2);
    assert!(msgp::read_tuple_header(&bytes, 3).is_err());
    assert!(msgp::read_tuple_header(&text("x"), 2).is_err());
}

// ---- maps and sets ----

fn numbers_by_name() -> IndexMap<String, i64> {
    let mut source = IndexMap::new();
    source.insert("one".to_string(), 1_i64);
    source.insert("two".to_string(), 2);
    source
}

#[test]
fn maps_of_every_collection_type_round_trip() {
    let bytes = msgp::append_map_of(Vec::new(), numbers_by_name().iter(), encode_text, encode_number).unwrap();
    let mut hash: HashMap<String, i64> = HashMap::new();
    let mut tree: BTreeMap<String, i64> = BTreeMap::new();
    let mut ordered: IndexMap<String, i64> = IndexMap::new();
    assert!(msgp::read_map_into(&bytes, &mut hash, decode_text, decode_number).unwrap().is_empty());
    assert!(msgp::read_map_into(&bytes, &mut tree, decode_text, decode_number).unwrap().is_empty());
    assert!(msgp::read_map_into(&bytes, &mut ordered, decode_text, decode_number).unwrap().is_empty());
    assert_eq!(hash.len(), 2);
    assert_eq!(tree["two"], 2);
    assert_eq!(ordered.keys().collect::<Vec<_>>(), ["one", "two"]);
}

fn bad_key_map() -> Vec<u8> {
    let mut bytes = msgp::append_map_header(Vec::new(), 1);
    bytes = msgp::append_int64(bytes, 1);
    bytes.extend(nil());
    bytes
}

fn bad_value_map() -> Vec<u8> {
    let mut bytes = msgp::append_map_header(Vec::new(), 1);
    bytes.extend(text("k"));
    bytes.extend(text("not a number"));
    bytes
}

fn every_map_read_failure<M: msgp::MapSlot<String, i64>>(mut slot: M) {
    assert!(msgp::read_map_into(&bad_key_map(), &mut slot, decode_text, decode_number).is_err());
    assert!(msgp::read_map_into(&bad_value_map(), &mut slot, decode_text, decode_number).is_err());
    assert!(msgp::read_map_into(&text("x"), &mut slot, decode_text, decode_number).is_err());
}

#[test]
fn a_map_fails_on_a_failing_key_or_value_and_on_a_bad_header() {
    let mut poisoned_key = numbers_by_name();
    poisoned_key.insert("poison".to_string(), 3);
    assert!(msgp::append_map_of(Vec::new(), poisoned_key.iter(), encode_text, encode_number).is_err());
    let mut poisoned_value = numbers_by_name();
    poisoned_value.insert("three".to_string(), -1);
    assert!(msgp::append_map_of(Vec::new(), poisoned_value.iter(), encode_text, encode_number).is_err());
    every_map_read_failure(HashMap::new());
    every_map_read_failure(BTreeMap::new());
    every_map_read_failure(IndexMap::new());
}

fn map_with_a_nil_value() -> Vec<u8> {
    let mut bytes = msgp::append_map_header(Vec::new(), 2);
    bytes.extend(text("kept"));
    bytes = msgp::append_int64(bytes, 7);
    bytes.extend(text("nil"));
    bytes.extend(nil());
    bytes
}

#[test]
fn a_map_of_pointers_drops_the_nil_entries() {
    let mut map: HashMap<String, i64> = HashMap::new();
    assert!(msgp::read_present_map_into(&map_with_a_nil_value(), &mut map, decode_text, decode_number).unwrap().is_empty());
    assert_eq!(map, HashMap::from([("kept".to_string(), 7)]));
    let mut bad_key = msgp::append_map_header(Vec::new(), 1);
    bad_key = msgp::append_int64(bad_key, 1);
    bad_key.extend(nil());
    assert!(msgp::read_present_map_into(&bad_key, &mut map, decode_text, decode_number).is_err());
    let mut bad_value = msgp::append_map_header(Vec::new(), 1);
    bad_value.extend(text("k"));
    bad_value.extend(text("not a number"));
    assert!(msgp::read_present_map_into(&bad_value, &mut map, decode_text, decode_number).is_err());
    assert!(msgp::read_present_map_into(&text("x"), &mut map, decode_text, decode_number).is_err());
}

#[test]
fn a_set_is_a_map_of_empty_maps() {
    let keys: BTreeSet<String> = ["a".to_string(), "b".to_string()].into();
    let bytes = msgp::append_set_of(Vec::new(), keys.iter(), encode_text).unwrap();
    assert_eq!(bytes, [0x82, 0xa1, b'a', 0x80, 0xa1, b'b', 0x80]);
    let mut tree: BTreeSet<String> = BTreeSet::new();
    let mut hash: HashSet<String> = HashSet::new();
    assert!(msgp::read_set_into(&bytes, &mut tree, decode_text).unwrap().is_empty());
    assert!(msgp::read_set_into(&bytes, &mut hash, decode_text).unwrap().is_empty());
    assert_eq!(tree, keys);
    assert_eq!(hash.len(), 2);
}

fn every_set_read_failure<S: msgp::SetSlot<String>>(mut slot: S) {
    let keys: BTreeSet<String> = ["a".to_string()].into();
    let bytes = msgp::append_set_of(Vec::new(), keys.iter(), encode_text).unwrap();
    assert!(msgp::read_set_into(&bad_key_map(), &mut slot, decode_text).is_err());
    assert!(msgp::read_set_into(&bytes[..bytes.len() - 1], &mut slot, decode_text).is_err());
    assert!(msgp::read_set_into(&text("x"), &mut slot, decode_text).is_err());
}

#[test]
fn a_set_fails_on_a_failing_key_a_missing_value_and_a_bad_header() {
    let keys: BTreeSet<String> = ["poison".to_string()].into();
    assert!(msgp::append_set_of(Vec::new(), keys.iter(), encode_text).is_err());
    every_set_read_failure(BTreeSet::new());
    every_set_read_failure(HashSet::new());
}

// ---- options and pointers ----

#[test]
fn options_write_nil_or_what_the_caller_chooses_for_none() {
    let none: Option<String> = None;
    let some = Some("x".to_string());
    assert_eq!(msgp::append_option_of(Vec::new(), none.as_ref(), encode_text).unwrap(), [0xc0]);
    assert_eq!(msgp::append_option_of(Vec::new(), some.as_ref(), encode_text).unwrap(), [0xa1, b'x']);
    let empty_array = |option: Option<&String>| msgp::append_option_or(Vec::new(), option, |output| msgp::append_array_header(output, 0), encode_text).unwrap();
    assert_eq!(empty_array(none.as_ref()), [0x90]);
    assert_eq!(empty_array(some.as_ref()), [0xa1, b'x']);
    assert_eq!(msgp::append_nil_when(Vec::new(), true, encode_true).unwrap(), [0xc0]);
    assert_eq!(msgp::append_nil_when(Vec::new(), false, encode_true).unwrap(), [0xc3]);
}

#[test]
fn the_containers_of_encoders_that_cannot_fail_write_the_bytes_of_their_twins() {
    let plain_text = |output: Vec<u8>, item: &String| msgp::append_string(output, item);
    let plain_number = |output: Vec<u8>, item: &i64| msgp::append_int64(output, *item);
    assert_eq!(
        msgp::append_array_with(Vec::new(), words().iter(), plain_text),
        msgp::append_array_of(Vec::new(), words().iter(), encode_text).unwrap()
    );
    let numbers = numbers_by_name();
    assert_eq!(
        msgp::append_map_with(Vec::new(), numbers.iter(), plain_text, plain_number),
        msgp::append_map_of(Vec::new(), numbers.iter(), encode_text, encode_number).unwrap()
    );
    let keys: BTreeSet<String> = ["a".to_string(), "b".to_string()].into();
    assert_eq!(
        msgp::append_set_with(Vec::new(), keys.iter(), plain_text),
        msgp::append_set_of(Vec::new(), keys.iter(), encode_text).unwrap()
    );
    let none: Option<String> = None;
    let some = Some("x".to_string());
    assert_eq!(msgp::append_option_with(Vec::new(), none.as_ref(), plain_text), [0xc0]);
    assert_eq!(msgp::append_option_with(Vec::new(), some.as_ref(), plain_text), [0xa1, b'x']);
    let empty_array = |option: Option<&String>| msgp::append_option_or_with(Vec::new(), option, |output| msgp::append_array_header(output, 0), plain_text);
    assert_eq!(empty_array(none.as_ref()), [0x90]);
    assert_eq!(empty_array(some.as_ref()), [0xa1, b'x']);
    let write_true = |output: Vec<u8>| msgp::append_bool(output, true);
    assert_eq!(msgp::append_nil_when_with(Vec::new(), true, write_true), [0xc0]);
    assert_eq!(msgp::append_nil_when_with(Vec::new(), false, write_true), [0xc3]);
}

fn assert_plain_option_pointer() -> Option<String> {
    let mut plain: Option<String> = Some("old".to_string());
    assert!(msgp::read_option_into(&nil(), &mut plain, decode_text).unwrap().is_empty());
    assert_eq!(plain, None);
    msgp::read_option_into(&text("v"), &mut plain, decode_text).unwrap();
    assert_eq!(plain.as_deref(), Some("v"));
    plain
}

fn assert_boxed_option_pointer() -> Option<Box<String>> {
    let mut boxed: Option<Box<String>> = None;
    msgp::read_boxed_option_into(&text("v"), &mut boxed, decode_text).unwrap();
    assert_eq!(boxed.as_deref().map(String::as_str), Some("v"));
    msgp::read_boxed_option_into(&nil(), &mut boxed, decode_text).unwrap();
    assert!(boxed.is_none());
    boxed
}

fn assert_shared_option_pointer() -> Option<Arc<String>> {
    let mut shared: Option<Arc<String>> = None;
    msgp::read_shared_option_into(&text("v"), &mut shared, decode_text).unwrap();
    assert_eq!(shared.as_deref().map(String::as_str), Some("v"));
    msgp::read_shared_option_into(&nil(), &mut shared, decode_text).unwrap();
    assert!(shared.is_none());
    shared
}

#[test]
fn pointers_read_nil_as_none_and_a_value_as_a_fresh_one() {
    let mut plain = assert_plain_option_pointer();
    let mut boxed = assert_boxed_option_pointer();
    let mut shared = assert_shared_option_pointer();
    assert!(msgp::read_option_into(&msgp::append_int64(Vec::new(), 1), &mut plain, decode_text).is_err());
    assert!(msgp::read_boxed_option_into(&msgp::append_int64(Vec::new(), 1), &mut boxed, decode_text).is_err());
    assert!(msgp::read_shared_option_into(&msgp::append_int64(Vec::new(), 1), &mut shared, decode_text).is_err());
}

#[test]
fn values_that_are_always_present_fill_boxes_and_options() {
    let mut some: Option<String> = None;
    msgp::read_some_into(&text("v"), &mut some, decode_text).unwrap();
    assert_eq!(some.as_deref(), Some("v"));
    assert!(msgp::read_some_into(&msgp::append_int64(Vec::new(), 1), &mut some, decode_text).is_err());
    let mut boxed = Box::new(String::new());
    msgp::read_box_into(&text("v"), &mut boxed, decode_text).unwrap();
    assert_eq!(*boxed, "v");
    assert!(msgp::read_box_into(&msgp::append_int64(Vec::new(), 1), &mut boxed, decode_text).is_err());
}

#[test]
fn nil_resets_nilable_and_defaulted_slots() {
    let list = msgp::append_array_of(Vec::new(), ["x".to_string()].iter(), encode_text).unwrap();
    let mut nilable: msgp::Nilable<Vec<String>> = msgp::Nilable::new(vec!["old".to_string()]);
    msgp::read_nilable_into(&nil(), &mut nilable, decode_texts).unwrap();
    assert!(nilable.is_nil());
    msgp::read_nilable_into(&list, &mut nilable, decode_texts).unwrap();
    assert!(!nilable.is_nil());
    assert_eq!(*nilable, ["x".to_string()]);
    assert!(msgp::read_nilable_into(&array_of_one_number(), &mut nilable, decode_texts).is_err());
    let mut value = "old".to_string();
    msgp::read_default_on_nil_into(&nil(), &mut value, decode_text).unwrap();
    assert!(value.is_empty());
    msgp::read_default_on_nil_into(&text("new"), &mut value, decode_text).unwrap();
    assert_eq!(value, "new");
}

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

numbers_convert!(
    convert_i8: i8, convert_i16: i16, convert_i32: i32, convert_i64: i64, convert_isize: isize, convert_u8: u8,
    convert_u16: u16, convert_u32: u32, convert_u64: u64, convert_usize: usize, convert_f32: f32, convert_f64: f64
);

#[test]
fn numbers_convert_between_every_primitive_like_an_as_cast() {
    convert_i8();
    convert_i16();
    convert_i32();
    convert_i64();
    convert_isize();
    convert_u8();
    convert_u16();
    convert_u32();
    convert_u64();
    convert_usize();
    convert_f32();
    convert_f64();
    assert_eq!(<u8 as FromWire<i64>>::from_wire(300), 300_i64 as u8);
    assert_eq!(<i32 as FromWire<u64>>::from_wire(u64::MAX), u64::MAX as i32);
    assert_eq!(<f32 as FromWire<f64>>::from_wire(0.5), 0.5_f32);
    assert_eq!(<f64 as FromWire<u32>>::from_wire(3), 3.0_f64);
}

fn assert_wire_value_errors() {
    let mut small = 0_u8;
    msgp::read_value_into(&msgp::append_int64(Vec::new(), 300), &mut small, msgp::read_int64_bytes).unwrap();
    assert_eq!(small, 300_i64 as u8);
    assert!(msgp::read_value_into(&text("x"), &mut small, msgp::read_int64_bytes).is_err());
    let garbage = text("x");
    assert!(msgp::read_value_into(&garbage, &mut false, msgp::read_bool_bytes).is_err());
    assert!(msgp::read_value_into(&garbage, &mut Vec::<u8>::new(), msgp::read_bytes_bytes).is_err());
    assert!(msgp::read_value_into(&garbage, &mut Timestamp::default(), msgp::read_go_time_bytes).is_err());
    assert!(msgp::read_value_into(&garbage, &mut std::time::Duration::default(), msgp::read_duration_bytes).is_err());
    assert!(msgp::read_value_into(&msgp::append_int64(Vec::new(), 1), &mut String::new(), msgp::read_string_bytes).is_err());
}

fn assert_wire_values_read() {
    let mut flag = false;
    msgp::read_value_into(&msgp::append_bool(Vec::new(), true), &mut flag, msgp::read_bool_bytes).unwrap();
    assert!(flag);
    let mut data: Vec<u8> = Vec::new();
    msgp::read_value_into(&msgp::append_bytes(Vec::new(), &[1, 2]), &mut data, msgp::read_bytes_bytes).unwrap();
    assert_eq!(data, [1, 2]);
    let mut time = Timestamp::default();
    let written = Timestamp::default();
    msgp::read_value_into(&msgp::append_go_time(Vec::new(), written), &mut time, msgp::read_go_time_bytes).unwrap();
    assert_eq!(time, written);
    let mut span = std::time::Duration::ZERO;
    msgp::read_value_into(&msgp::append_duration(Vec::new(), 1_500), &mut span, msgp::read_duration_bytes).unwrap();
    assert_eq!(span, std::time::Duration::from_nanos(1_500));
    msgp::read_value_into(&msgp::append_duration(Vec::new(), -5), &mut span, msgp::read_duration_bytes).unwrap();
    assert_eq!(span, std::time::Duration::ZERO);
}

#[test]
fn wire_values_convert_to_the_field_type() {
    assert_wire_value_errors();
    assert_wire_values_read();
}

#[test]
fn a_mapped_value_is_stored_by_the_caller() {
    let mut pair = (0_i64, 0_i64);
    let store_doubled = |target: &mut (i64, i64), value: i64| target.1 = value * 2;
    msgp::read_mapped_into(&msgp::append_int64(Vec::new(), 4), &mut pair, msgp::read_int64_bytes, store_doubled).unwrap();
    assert_eq!(pair, (0, 8));
    assert!(msgp::read_mapped_into(&text("x"), &mut pair, msgp::read_int64_bytes, store_doubled).is_err());
}

// ---- messages decoded field by field ----

#[derive(Default)]
struct Sample {
    name: String,
    size: i64,
    note: String,
}

impl Sample {
    fn decode_name<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        decode_text(bytes, &mut self.name)
    }

    fn decode_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        decode_number(bytes, &mut self.size)
    }

    fn decode_note<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        decode_text(bytes, &mut self.note)
    }
}

const SAMPLE_FIELDS: &[msgp::FieldDecoder<Sample>] = &[
    msgp::FieldDecoder { name: "Name", bit: 0, decode: Sample::decode_name },
    msgp::FieldDecoder { name: "Size", bit: 0, decode: Sample::decode_size },
    msgp::FieldDecoder { name: "Note", bit: 0x1, decode: Sample::decode_note },
];

fn sample_bytes(with_note: bool) -> Vec<u8> {
    let mut bytes = msgp::append_map_header(Vec::new(), if with_note { 4 } else { 3 });
    bytes.extend(text("Name"));
    bytes.extend(text("n"));
    bytes.extend(text("Unknown"));
    bytes = msgp::append_array_header(bytes, 0);
    bytes.extend(text("Size"));
    bytes = msgp::append_int64(bytes, 9);
    if with_note {
        bytes.extend(text("Note"));
        bytes.extend(text("hello"));
    }
    bytes
}

#[test]
fn a_map_codec_dispatches_by_name_and_skips_unknown_keys() {
    let mut sample = Sample::default();
    let bytes = sample_bytes(true);
    let rest = msgp::read_map_fields(&mut sample, &bytes, SAMPLE_FIELDS).unwrap();
    assert!(rest.is_empty());
    assert_eq!((sample.name.as_str(), sample.size, sample.note.as_str()), ("n", 9, "hello"));
}

#[test]
fn a_map_codec_fails_on_a_bad_header_key_value_or_skipped_value() {
    let mut sample = Sample::default();
    assert!(msgp::read_map_fields(&mut sample, &text("x"), SAMPLE_FIELDS).is_err());
    let mut bad_key = msgp::append_map_header(Vec::new(), 1);
    bad_key = msgp::append_int64(bad_key, 1);
    bad_key.extend(nil());
    assert!(msgp::read_map_fields(&mut sample, &bad_key, SAMPLE_FIELDS).is_err());
    let mut bad_value = msgp::append_map_header(Vec::new(), 1);
    bad_value.extend(text("Size"));
    bad_value.extend(text("not a number"));
    assert!(msgp::read_map_fields(&mut sample, &bad_value, SAMPLE_FIELDS).is_err());
    let mut bad_skip = msgp::append_map_header(Vec::new(), 1);
    bad_skip.extend(text("Unknown"));
    assert!(msgp::read_map_fields(&mut sample, &bad_skip, SAMPLE_FIELDS).is_err());
}

#[test]
fn the_seen_mask_clears_an_omitted_field() {
    let mut sample = Sample { note: "stale".to_string(), ..Sample::default() };
    let without_note = sample_bytes(false);
    let (rest, seen) = msgp::read_map_fields_masked(&mut sample, &without_note, SAMPLE_FIELDS).unwrap();
    assert!(rest.is_empty());
    assert_eq!(seen, 0);
    msgp::clear_unless_seen(seen, 0x1, &mut sample.note);
    assert!(sample.note.is_empty());
    let with_note = sample_bytes(true);
    let (_, seen) = msgp::read_map_fields_masked(&mut sample, &with_note, SAMPLE_FIELDS).unwrap();
    assert_eq!(seen, 0x1);
    msgp::clear_unless_seen(seen, 0x1, &mut sample.note);
    assert_eq!(sample.note, "hello");
}
