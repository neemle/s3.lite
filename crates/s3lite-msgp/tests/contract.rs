//! Contract of `s3lite-msgp` through its public API only: encode with `Append*`, decode with `Read*Bytes`, the
//! remaining slice is returned, malformed input is an error, and the tinylib time extension round-trips.
use std::collections::HashMap;

use s3lite_msgp as msgp;
use s3lite_time::Timestamp;

#[test]
fn a_struct_shaped_map_round_trips_and_leaves_no_remainder() {
    let mut test_append_map_header = msgp::append_map_header(Vec::new(), 3);
    test_append_map_header = msgp::append_string(test_append_map_header, "ID");
    test_append_map_header = msgp::append_bytes(test_append_map_header, &[1, 2, 3]);
    test_append_map_header = msgp::append_string(test_append_map_header, "Size");
    test_append_map_header = msgp::append_int64(test_append_map_header, -5);
    test_append_map_header = msgp::append_string(test_append_map_header, "On");
    test_append_map_header = msgp::append_bool(test_append_map_header, true);

    let (n, mut rest) = msgp::read_map_header_bytes(&test_append_map_header).unwrap();
    assert_eq!(n, 3);
    let (k, remaining) = msgp::read_map_key_zc(rest).unwrap();
    assert_eq!(k, b"ID");
    let (id, remaining) = msgp::read_bytes_bytes(remaining).unwrap();
    assert_eq!(id, vec![1, 2, 3]);
    rest = remaining;
    let (k, remaining) = msgp::read_map_key_zc(rest).unwrap();
    assert_eq!(k, b"Size");
    let (size, remaining) = msgp::read_int64_bytes(remaining).unwrap();
    assert_eq!(size, -5);
    let (k, remaining) = msgp::read_map_key_zc(remaining).unwrap();
    assert_eq!(k, b"On");
    let (on, remaining) = msgp::read_bool_bytes(remaining).unwrap();
    assert!(on);
    assert!(remaining.is_empty());
}

#[test]
fn skip_steps_over_a_whole_nested_value() {
    let mut test_append_array_header = msgp::append_array_header(Vec::new(), 2);
    test_append_array_header = msgp::append_map_header(test_append_array_header, 1);
    test_append_array_header = msgp::append_string(test_append_array_header, "k");
    test_append_array_header = msgp::append_uint64(test_append_array_header, u64::MAX);
    test_append_array_header = msgp::append_nil(test_append_array_header);
    let tail = msgp::append_string(Vec::new(), "after");
    test_append_array_header.extend_from_slice(&tail);

    let rest = msgp::skip(&test_append_array_header).unwrap();
    assert_eq!(rest, &tail[..]);
    assert_eq!(msgp::read_string_bytes(rest).unwrap().0, "after");
}

#[test]
fn integers_use_the_smallest_width_and_unsigned_values_read_back() {
    assert_eq!(msgp::append_uint64(Vec::new(), 5), vec![0x05]);
    assert_eq!(msgp::append_uint64(Vec::new(), 300), vec![0xcd, 0x01, 0x2c]);
    assert_eq!(msgp::append_int64(Vec::new(), -1), vec![0xff]);
    let (number, rest) = msgp::read_uint64_bytes(&[0xcd, 0x01, 0x2c]).unwrap();
    assert_eq!((number, rest.len()), (300, 0));
}

#[test]
fn maps_of_strings_round_trip() {
    let mut map = HashMap::new();
    map.insert("a".to_string(), "1".to_string());
    map.insert("b".to_string(), "2".to_string());
    let test_append_map_str_str = msgp::append_map_str_str(Vec::new(), &map);
    let (back, rest) = msgp::read_map_str_str_bytes(&test_append_map_str_str).unwrap();
    assert_eq!(back, map);
    assert!(rest.is_empty());
}

#[test]
fn the_time_extension_round_trips_with_nanosecond_precision() {
    let secs_nanos = Timestamp::from_secs_nanos(1_700_000_000, 123_456_789);
    let test_append_time = msgp::append_time(Vec::new(), secs_nanos.clone());
    let (back, rest) = msgp::read_time_bytes(&test_append_time).unwrap();
    assert!(rest.is_empty());
    assert_eq!(back, secs_nanos);
}

#[test]
fn truncated_and_mistyped_input_is_an_error_not_a_panic() {
    let test_append_string = msgp::append_string(Vec::new(), "hello");
    assert!(msgp::read_string_bytes(&test_append_string[..3]).is_err());
    assert!(msgp::read_int64_bytes(&test_append_string).is_err());
    assert!(msgp::read_map_header_bytes(&[]).is_err());
    // A corrupt 32-bit array count must not be accepted as a size.
    assert!(msgp::read_array_header_bytes(&[0xdd, 0xff, 0xff, 0xff, 0xff]).is_err());
}

#[test]
fn an_optional_box_is_cleared_by_nil_and_decoded_otherwise() {
    fn decode<'a>(value: &mut i64, input: &'a [u8]) -> anyhow::Result<&'a [u8]> {
        let (decoded, rest) = msgp::read_int_bytes(input)?;
        *value = decoded;
        Ok(rest)
    }
    let mut slot: Option<Box<i64>> = Some(Box::new(7));

    let nil = msgp::append_nil(Vec::new());
    assert!(msgp::read_opt_box(&nil, &mut slot, &["Slot"], decode).unwrap().is_empty());
    assert!(slot.is_none());

    let number = msgp::append_int(Vec::new(), -3);
    assert!(msgp::read_opt_box(&number, &mut slot, &["Slot"], decode).unwrap().is_empty());
    assert_eq!(slot.as_deref(), Some(&-3));

    let error = msgp::read_opt_box(&[0xc1], &mut slot, &["Slot"], decode).unwrap_err();
    assert!(error.to_string().contains("Slot"), "{error}");
    assert_eq!(slot.as_deref(), Some(&-3), "a failed decode leaves the slot alone");
}
