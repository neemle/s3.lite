//! Contract of `s3lite-msgp` through its public API only: encode with `Append*`, decode with `Read*Bytes`, the
//! remaining slice is returned, malformed input is an error, and the tinylib time extension round-trips.
use std::collections::HashMap;

use s3lite_msgp as msgp;
use s3lite_time::Timestamp;

#[test]
fn a_struct_shaped_map_round_trips_and_leaves_no_remainder() {
    let mut o = msgp::append_map_header(Vec::new(), 3);
    o = msgp::append_string(o, "ID");
    o = msgp::append_bytes(o, &[1, 2, 3]);
    o = msgp::append_string(o, "Size");
    o = msgp::append_int64(o, -5);
    o = msgp::append_string(o, "On");
    o = msgp::append_bool(o, true);

    let (n, mut rest) = msgp::read_map_header_bytes(&o).unwrap();
    assert_eq!(n, 3);
    let (k, r) = msgp::read_map_key_zc(rest).unwrap();
    assert_eq!(k, b"ID");
    let (id, r) = msgp::read_bytes_bytes(r).unwrap();
    assert_eq!(id, vec![1, 2, 3]);
    rest = r;
    let (k, r) = msgp::read_map_key_zc(rest).unwrap();
    assert_eq!(k, b"Size");
    let (size, r) = msgp::read_int64_bytes(r).unwrap();
    assert_eq!(size, -5);
    let (k, r) = msgp::read_map_key_zc(r).unwrap();
    assert_eq!(k, b"On");
    let (on, r) = msgp::read_bool_bytes(r).unwrap();
    assert!(on);
    assert!(r.is_empty());
}

#[test]
fn skip_steps_over_a_whole_nested_value() {
    let mut o = msgp::append_array_header(Vec::new(), 2);
    o = msgp::append_map_header(o, 1);
    o = msgp::append_string(o, "k");
    o = msgp::append_uint64(o, u64::MAX);
    o = msgp::append_nil(o);
    let tail = msgp::append_string(Vec::new(), "after");
    o.extend_from_slice(&tail);

    let rest = msgp::skip(&o).unwrap();
    assert_eq!(rest, &tail[..]);
    assert_eq!(msgp::read_string_bytes(rest).unwrap().0, "after");
}

#[test]
fn integers_use_the_smallest_width_and_unsigned_values_read_back() {
    assert_eq!(msgp::append_uint64(Vec::new(), 5), vec![0x05]);
    assert_eq!(msgp::append_uint64(Vec::new(), 300), vec![0xcd, 0x01, 0x2c]);
    assert_eq!(msgp::append_int64(Vec::new(), -1), vec![0xff]);
    let (v, r) = msgp::read_uint64_bytes(&[0xcd, 0x01, 0x2c]).unwrap();
    assert_eq!((v, r.len()), (300, 0));
}

#[test]
fn maps_of_strings_round_trip() {
    let mut m = HashMap::new();
    m.insert("a".to_string(), "1".to_string());
    m.insert("b".to_string(), "2".to_string());
    let o = msgp::append_map_str_str(Vec::new(), &m);
    let (back, rest) = msgp::read_map_str_str_bytes(&o).unwrap();
    assert_eq!(back, m);
    assert!(rest.is_empty());
}

#[test]
fn the_time_extension_round_trips_with_nanosecond_precision() {
    let t = Timestamp::from_secs_nanos(1_700_000_000, 123_456_789);
    let o = msgp::append_time(Vec::new(), t.clone());
    let (back, rest) = msgp::read_time_bytes(&o).unwrap();
    assert!(rest.is_empty());
    assert_eq!(back, t);
}

#[test]
fn truncated_and_mistyped_input_is_an_error_not_a_panic() {
    let o = msgp::append_string(Vec::new(), "hello");
    assert!(msgp::read_string_bytes(&o[..3]).is_err());
    assert!(msgp::read_int64_bytes(&o).is_err());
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
