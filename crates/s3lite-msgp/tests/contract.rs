//! Contract of `s3lite-msgp` through its public API only: encode with `Append*`, decode with `Read*Bytes`, the
//! remaining slice is returned, malformed input is an error, and the tinylib time extension round-trips.
use std::collections::HashMap;

use s3lite_msgp as msgp;
use s3lite_time::Timestamp;

#[test]
fn a_struct_shaped_map_round_trips_and_leaves_no_remainder() {
    let mut o = msgp::AppendMapHeader(Vec::new(), 3);
    o = msgp::AppendString(o, "ID");
    o = msgp::AppendBytes(o, &[1, 2, 3]);
    o = msgp::AppendString(o, "Size");
    o = msgp::AppendInt64(o, -5);
    o = msgp::AppendString(o, "On");
    o = msgp::AppendBool(o, true);

    let (n, mut rest) = msgp::ReadMapHeaderBytes(&o).unwrap();
    assert_eq!(n, 3);
    let (k, r) = msgp::ReadMapKeyZC(rest).unwrap();
    assert_eq!(k, b"ID");
    let (id, r) = msgp::ReadBytesBytes(r).unwrap();
    assert_eq!(id, vec![1, 2, 3]);
    rest = r;
    let (k, r) = msgp::ReadMapKeyZC(rest).unwrap();
    assert_eq!(k, b"Size");
    let (size, r) = msgp::ReadInt64Bytes(r).unwrap();
    assert_eq!(size, -5);
    let (k, r) = msgp::ReadMapKeyZC(r).unwrap();
    assert_eq!(k, b"On");
    let (on, r) = msgp::ReadBoolBytes(r).unwrap();
    assert!(on);
    assert!(r.is_empty());
}

#[test]
fn skip_steps_over_a_whole_nested_value() {
    let mut o = msgp::AppendArrayHeader(Vec::new(), 2);
    o = msgp::AppendMapHeader(o, 1);
    o = msgp::AppendString(o, "k");
    o = msgp::AppendUint64(o, u64::MAX);
    o = msgp::AppendNil(o);
    let tail = msgp::AppendString(Vec::new(), "after");
    o.extend_from_slice(&tail);

    let rest = msgp::Skip(&o).unwrap();
    assert_eq!(rest, &tail[..]);
    assert_eq!(msgp::ReadStringBytes(rest).unwrap().0, "after");
}

#[test]
fn integers_use_the_smallest_width_and_unsigned_values_read_back() {
    assert_eq!(msgp::AppendUint64(Vec::new(), 5), vec![0x05]);
    assert_eq!(msgp::AppendUint64(Vec::new(), 300), vec![0xcd, 0x01, 0x2c]);
    assert_eq!(msgp::AppendInt64(Vec::new(), -1), vec![0xff]);
    let (v, r) = msgp::ReadUint64Bytes(&[0xcd, 0x01, 0x2c]).unwrap();
    assert_eq!((v, r.len()), (300, 0));
}

#[test]
fn maps_of_strings_round_trip() {
    let mut m = HashMap::new();
    m.insert("a".to_string(), "1".to_string());
    m.insert("b".to_string(), "2".to_string());
    let o = msgp::AppendMapStrStr(Vec::new(), &m);
    let (back, rest) = msgp::ReadMapStrStrBytes(&o).unwrap();
    assert_eq!(back, m);
    assert!(rest.is_empty());
}

#[test]
fn the_time_extension_round_trips_with_nanosecond_precision() {
    let t = Timestamp::from_secs_nanos(1_700_000_000, 123_456_789);
    let o = msgp::AppendTime(Vec::new(), t.clone());
    let (back, rest) = msgp::ReadTimeBytes(&o).unwrap();
    assert!(rest.is_empty());
    assert_eq!(back, t);
}

#[test]
fn truncated_and_mistyped_input_is_an_error_not_a_panic() {
    let o = msgp::AppendString(Vec::new(), "hello");
    assert!(msgp::ReadStringBytes(&o[..3]).is_err());
    assert!(msgp::ReadInt64Bytes(&o).is_err());
    assert!(msgp::ReadMapHeaderBytes(&[]).is_err());
    // A corrupt 32-bit array count must not be accepted as a size.
    assert!(msgp::ReadArrayHeaderBytes(&[0xdd, 0xff, 0xff, 0xff, 0xff]).is_err());
}
