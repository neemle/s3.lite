use s3lite_msgp as msgp;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use anyhow::{Result, anyhow};
use indexmap::IndexMap;
use s3lite_msgp::{FromWire, Number, Wide};
use s3lite_time::Timestamp;

/// The text "poison" is refused: one encoder type covers the success and the failure of every container encoder.
pub(super) fn encode_text(output: Vec<u8>, text: &String) -> Result<Vec<u8>> {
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

pub(super) fn decode_text<'a>(bytes: &'a [u8], slot: &mut String) -> Result<&'a [u8]> {
    msgp::read_value_into(bytes, slot, msgp::read_string_bytes)
}

pub(super) fn decode_number<'a>(bytes: &'a [u8], slot: &mut i64) -> Result<&'a [u8]> {
    msgp::read_value_into(bytes, slot, msgp::read_int64_bytes)
}

pub(super) fn decode_texts<'a>(bytes: &'a [u8], slot: &mut Vec<String>) -> Result<&'a [u8]> {
    msgp::read_array_into(bytes, slot, decode_text)
}

pub(super) fn text(value: &str) -> Vec<u8> {
    msgp::append_string(Vec::new(), value)
}

pub(super) fn nil() -> Vec<u8> {
    msgp::append_nil(Vec::new())
}

/// An array of one integer: every text decoder fails on it, every number decoder reads it.
pub(super) fn array_of_one_number() -> Vec<u8> {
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
