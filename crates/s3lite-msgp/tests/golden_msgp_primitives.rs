//! Byte-level vectors for vendor::msgp (DOS-83 M2.2). The expected bytes are what tinylib/msgp writes (smallest
//! width, signed markers for `Int*`, unsigned markers for `Uint*`, bin vs str, str8/16/32 thresholds, map/array
//! 16/32 headers, time extension 5), taken from the msgpack spec and from the reference golden files in the
//! reference tree.
use s3lite_time::Timestamp;
use chrono::{TimeZone, Utc};
use s3lite_msgp as msgp;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|x| format!("{x:02x}")).collect()
}

#[test]
fn int_markers_are_signed_and_smallest() {
    let cases: &[(i64, &str)] = &[
        (0, "00"),
        (127, "7f"),
        (128, "d10080"),
        (32767, "d17fff"),
        (32768, "d200008000"),
        (2147483647, "d27fffffff"),
        (2147483648, "d30000000080000000"),
        (-1, "ff"),
        (-32, "e0"),
        (-33, "d0df"),
        (-128, "d080"),
        (-129, "d1ff7f"),
        (-32768, "d18000"),
        (-32769, "d2ffff7fff"),
        (-2147483648, "d280000000"),
        (-2147483649, "d3ffffffff7fffffff"),
    ];
    for (value, want) in cases {
        assert_eq!(hex(&msgp::append_int64(Vec::new(), *value)), *want, "AppendInt64({value})");
        let test_append_int64 = msgp::append_int64(Vec::new(), *value);
        let (back, rest) = msgp::read_int64_bytes(&test_append_int64).unwrap();
        assert_eq!((back, rest.len()), (*value, 0));
    }
}

#[test]
fn uint_markers_are_unsigned_and_smallest() {
    let cases: &[(u64, &str)] = &[
        (0, "00"),
        (127, "7f"),
        (128, "cc80"),
        (255, "ccff"),
        (256, "cd0100"),
        (65535, "cdffff"),
        (65536, "ce00010000"),
        (4294967295, "ceffffffff"),
        (4294967296, "cf0000000100000000"),
        (u64::MAX, "cfffffffffffffffff"),
    ];
    for (value, want) in cases {
        assert_eq!(hex(&msgp::append_uint64(Vec::new(), *value)), *want, "AppendUint64({value})");
        let test_append_uint64 = msgp::append_uint64(Vec::new(), *value);
        assert_eq!(msgp::read_uint64_bytes(&test_append_uint64).unwrap().0, *value);
    }
}

#[test]
fn readers_accept_both_int_families_like_tinylib() {
    // The reference writes `int` as signed markers but a uint reader must accept them and vice versa (values
    // that fit).
    assert_eq!(msgp::read_int64_bytes(&[0xcd, 0x01, 0x00]).unwrap().0, 256);
    assert_eq!(msgp::read_uint64_bytes(&[0xd1, 0x01, 0x00]).unwrap().0, 256);
    assert!(msgp::read_uint64_bytes(&[0xff]).is_err(), "negative into unsigned");
    assert!(msgp::read_int64_bytes(&[0xcf, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]).is_err(), "u64 overflow into i64");
    assert!(msgp::read_int32_bytes(&[0xd3, 0, 0, 0, 1, 0, 0, 0, 0]).is_err(), "int32 overflow");
}

fn assert_string_thresholds() {
    let text = |n: usize| msgp::append_string(Vec::new(), &"a".repeat(n));
    assert_eq!(hex(&text(0)), "a0");
    assert_eq!(text(31)[0], 0xbf);
    assert_eq!(&text(32)[..2], &[0xd9, 32]);
    assert_eq!(&text(255)[..2], &[0xd9, 255]);
    assert_eq!(&text(256)[..3], &[0xda, 1, 0]);
    assert_eq!(&text(65536)[..5], &[0xdb, 0, 1, 0, 0]);
}

fn assert_bin_thresholds() {
    let bn = |n: usize| msgp::append_bytes(Vec::new(), &vec![7u8; n]);
    assert_eq!(hex(&bn(0)), "c400");
    assert_eq!(&bn(255)[..2], &[0xc4, 255]);
    assert_eq!(&bn(256)[..3], &[0xc5, 1, 0]);
    assert_eq!(&bn(65536)[..5], &[0xc6, 0, 1, 0, 0]);
}

fn assert_collection_header_thresholds() {
    assert_eq!(hex(&msgp::append_map_header(Vec::new(), 15)), "8f");
    assert_eq!(hex(&msgp::append_map_header(Vec::new(), 16)), "de0010");
    assert_eq!(hex(&msgp::append_map_header(Vec::new(), 65536)), "df00010000");
    assert_eq!(hex(&msgp::append_array_header(Vec::new(), 15)), "9f");
    assert_eq!(hex(&msgp::append_array_header(Vec::new(), 16)), "dc0010");
    assert_eq!(hex(&msgp::append_array_header(Vec::new(), 65536)), "dd00010000");
}

#[test]
fn string_bin_and_headers_thresholds() {
    assert_string_thresholds();
    assert_bin_thresholds();
    assert_collection_header_thresholds();
}

#[test]
fn bin_is_not_a_string_and_keys_accept_both() {
    let bin = msgp::append_bytes(Vec::new(), b"ab");
    assert_eq!(msgp::read_map_key_zc(&bin).unwrap().0, b"ab");
    let state = msgp::append_string(Vec::new(), "ab");
    assert!(msgp::read_bytes_bytes(&state).is_err(), "str is not bin");
    let mut into = [0u8; 3];
    assert!(msgp::read_exact_bytes(&bin, &mut into[..]).is_err(), "ReadExactBytes enforces the length");
    let mut into2 = [0u8; 2];
    assert!(msgp::read_exact_bytes(&bin, &mut into2[..]).unwrap().is_empty());
    assert_eq!(&into2, b"ab");
}

#[test]
fn non_utf8_strings_keep_every_byte() {
    let raw = [0xa3, 0xff, 0xfe, 0x41];
    let (text, rest) = msgp::read_string_bytes(&raw).unwrap();
    assert!(rest.is_empty());
    assert_eq!(msgp::append_string(Vec::new(), &text), raw);
    assert_eq!(msgp::append_string_from_bytes(Vec::new(), &[0xff, 0xfe, 0x41]), raw);
}

#[test]
fn time_is_extension_5_with_reference_zero_semantics() {
    // zero time: seconds -62135596800 = 0xFFFFFFF1886E0900, nanoseconds 0 (see the inventory / the reference tree
    // fixtures).
    let zero = "c70c05fffffff1886e090000000000";
    assert_eq!(hex(&msgp::append_time(Vec::new(), Timestamp::default())), zero);
    let epoch: Timestamp = Utc.timestamp_opt(0, 0).unwrap().into();
    assert_eq!(hex(&msgp::append_time(Vec::new(), epoch)), format!("c70c05{}", "00".repeat(12)));
    // The default Time is the reference's zero time: it is written as the zero time and the unix epoch stays a
    // real time.
    assert_eq!(hex(&msgp::append_wire_time(Vec::new(), Timestamp::default())), zero);
    assert_eq!(hex(&msgp::append_wire_time(Vec::new(), epoch)), format!("c70c05{}", "00".repeat(12)));
    let zero_bytes = hex_to_bytes(zero);
    let (token, rest) = msgp::read_wire_time_bytes(&zero_bytes).unwrap();
    assert_eq!((token, rest.len()), (Timestamp::default(), 0));
    assert_eq!(msgp::read_time_bytes(&hex_to_bytes(zero)).unwrap().0, Timestamp::default());
    // a real timestamp keeps seconds and nanoseconds: 1_700_000_000 = 0x6553F100, 123_456_789 = 0x075BCD15
    let ts: Timestamp = Utc.timestamp_opt(1_700_000_000, 123_456_789).unwrap().into();
    let test_append_wire_time = msgp::append_wire_time(Vec::new(), ts);
    assert_eq!(hex(&test_append_wire_time), "c70c0500000000" .to_string() + "6553f100" + "075bcd15");
    assert_eq!(msgp::read_wire_time_bytes(&test_append_wire_time).unwrap().0, ts);
    // other extension types are rejected
    assert!(msgp::read_time_bytes(&hex_to_bytes("c70c06000000000000000000000000")).is_err());
}

fn hex_to_bytes(text: &str) -> Vec<u8> {
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap()).collect()
}

#[test]
fn floats_and_bools_and_nil() {
    assert_eq!(hex(&msgp::append_float64(Vec::new(), 1.5)), "cb3ff8000000000000");
    assert_eq!(hex(&msgp::append_float32(Vec::new(), 1.5)), "ca3fc00000");
    assert_eq!(msgp::read_float64_bytes(&hex_to_bytes("ca3fc00000")).unwrap().0, 1.5, "float32 widens");
    assert_eq!(hex(&msgp::append_bool(Vec::new(), true)), "c3");
    assert_eq!(hex(&msgp::append_bool(Vec::new(), false)), "c2");
    assert_eq!(hex(&msgp::append_nil(Vec::new())), "c0");
    assert!(msgp::is_nil(&[0xc0]) && !msgp::is_nil(&[0x00]) && !msgp::is_nil(&[]));
}

#[test]
fn skip_handles_every_family() {
    let mut items = Vec::new();
    items = msgp::append_map_header(items, 2);
    items = msgp::append_string(items, "a");
    items = msgp::append_array_header(items, 3);
    items = msgp::append_int64(items, -5);
    items = msgp::append_bytes(items, b"xyz");
    items = msgp::append_time(items, Timestamp::default());
    items = msgp::append_string(items, "f");
    items = msgp::append_float64(items, 2.0);
    let n = items.len();
    items.extend_from_slice(&[0xc3]);
    let rest = msgp::skip(&items).unwrap();
    assert_eq!(rest, &[0xc3], "Skip consumed exactly the first object (len {n})");
    assert!(msgp::skip(&items[..n - 1]).is_err(), "truncated input is an error");
}

#[test]
fn nilable_tracks_reference_nil_semantics() {
    let mut nilable: msgp::Nilable<Vec<u8>> = Default::default();
    assert!(nilable.is_nil() && nilable.is_empty());
    nilable.push(1);
    assert!(!nilable.is_nil(), "append makes it non-nil");
    let entry = msgp::Nilable::<Vec<u8>>::make();
    assert!(!entry.is_nil() && entry.is_empty());
    assert!(msgp::Nilable::<Vec<u8>>::nil().is_nil());
    assert_eq!(msgp::Nilable::<Vec<u8>>::nil(), msgp::Nilable::<Vec<u8>>::make(), "equality ignores nil-ness");
}

#[test]
fn the_typed_append_helpers_share_the_widths_of_the_64_bit_ones() {
    assert_eq!(msgp::append_int(Vec::new(), -129), msgp::append_int64(Vec::new(), -129));
    assert_eq!(msgp::append_int32(Vec::new(), -129), msgp::append_int64(Vec::new(), -129));
    assert_eq!(msgp::append_duration(Vec::new(), 1_000_000_000), msgp::append_int64(Vec::new(), 1_000_000_000));
    assert_eq!(hex(&msgp::append_uint(Vec::new(), 300)), "cd012c");
    assert_eq!(hex(&msgp::append_uint32(Vec::new(), 70000)), "ce00011170");
    assert_eq!(hex(&msgp::append_uint8(Vec::new(), 200)), "ccc8");
    let long = vec![b'z'; 70000];
    let encoded = msgp::append_string_from_bytes(Vec::new(), &long);
    assert_eq!(&encoded[..5], &[0xdb, 0, 1, 0x11, 0x70]);
    assert_eq!(msgp::read_string_bytes(&encoded).unwrap().0.len(), 70000);
}
