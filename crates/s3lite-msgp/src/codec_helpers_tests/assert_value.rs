use crate::codec_helpers_tests::convert_f32;
use crate::codec_helpers_tests::convert_f64;
use crate::codec_helpers_tests::convert_i16;
use crate::codec_helpers_tests::convert_i32;
use crate::codec_helpers_tests::convert_i64;
use crate::codec_helpers_tests::convert_i8;
use crate::codec_helpers_tests::convert_isize;
use crate::codec_helpers_tests::convert_u16;
use crate::codec_helpers_tests::convert_u32;
use crate::codec_helpers_tests::convert_u64;
use crate::codec_helpers_tests::convert_u8;
use crate::codec_helpers_tests::convert_usize;
use crate as msgp;
use std::sync::Arc;
use crate::FromWire;
use s3lite_time::Timestamp;
use crate::codec_helpers_tests::header_map::{array_of_one_number, decode_text, decode_texts, encode_text, nil, text};
use crate::codec_helpers_tests::sample::Sample;
use crate::codec_helpers_tests::constants::SAMPLE_FIELDS;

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
    assert!(msgp::read_value_into(&garbage, &mut Timestamp::default(), msgp::read_wire_time_bytes).is_err());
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
    msgp::read_value_into(&msgp::append_wire_time(Vec::new(), written), &mut time, msgp::read_wire_time_bytes).unwrap();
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
