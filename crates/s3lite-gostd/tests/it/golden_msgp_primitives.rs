//! Byte-level vectors for vendor::msgp (DOS-83 M2.2). The expected bytes are what tinylib/msgp writes (smallest
//! width, signed markers for `Int*`, unsigned markers for `Uint*`, bin vs str, str8/16/32 thresholds, map/array
//! 16/32 headers, time extension 5), taken from the msgpack spec and from the Go golden files in go-src.
use chrono::{TimeZone, Utc};
use s3lite_gostd::vendor::msgp;

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{:02x}", x)).collect()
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
    for (v, want) in cases {
        assert_eq!(hex(&msgp::AppendInt64(Vec::new(), *v)), *want, "AppendInt64({})", v);
        let b = msgp::AppendInt64(Vec::new(), *v);
        let (back, rest) = msgp::ReadInt64Bytes(&b).unwrap();
        assert_eq!((back, rest.len()), (*v, 0));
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
    for (v, want) in cases {
        assert_eq!(hex(&msgp::AppendUint64(Vec::new(), *v)), *want, "AppendUint64({})", v);
        let b = msgp::AppendUint64(Vec::new(), *v);
        assert_eq!(msgp::ReadUint64Bytes(&b).unwrap().0, *v);
    }
}

#[test]
fn readers_accept_both_int_families_like_tinylib() {
    // Go writes `int` as signed markers but a uint reader must accept them and vice versa (values that fit).
    assert_eq!(msgp::ReadInt64Bytes(&[0xcd, 0x01, 0x00]).unwrap().0, 256);
    assert_eq!(msgp::ReadUint64Bytes(&[0xd1, 0x01, 0x00]).unwrap().0, 256);
    assert!(msgp::ReadUint64Bytes(&[0xff]).is_err(), "negative into unsigned");
    assert!(msgp::ReadInt64Bytes(&[0xcf, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]).is_err(), "u64 overflow into i64");
    assert!(msgp::ReadInt8Bytes(&[0xd1, 0x01, 0x00]).is_err(), "int8 overflow");
}

#[test]
fn string_bin_and_headers_thresholds() {
    let s = |n: usize| msgp::AppendString(Vec::new(), &"a".repeat(n));
    assert_eq!(hex(&s(0)), "a0");
    assert_eq!(s(31)[0], 0xbf);
    assert_eq!(&s(32)[..2], &[0xd9, 32]);
    assert_eq!(&s(255)[..2], &[0xd9, 255]);
    assert_eq!(&s(256)[..3], &[0xda, 1, 0]);
    assert_eq!(&s(65536)[..5], &[0xdb, 0, 1, 0, 0]);
    let bn = |n: usize| msgp::AppendBytes(Vec::new(), &vec![7u8; n]);
    assert_eq!(hex(&bn(0)), "c400");
    assert_eq!(&bn(255)[..2], &[0xc4, 255]);
    assert_eq!(&bn(256)[..3], &[0xc5, 1, 0]);
    assert_eq!(&bn(65536)[..5], &[0xc6, 0, 1, 0, 0]);
    assert_eq!(hex(&msgp::AppendMapHeader(Vec::new(), 15)), "8f");
    assert_eq!(hex(&msgp::AppendMapHeader(Vec::new(), 16)), "de0010");
    assert_eq!(hex(&msgp::AppendMapHeader(Vec::new(), 65536)), "df00010000");
    assert_eq!(hex(&msgp::AppendArrayHeader(Vec::new(), 15)), "9f");
    assert_eq!(hex(&msgp::AppendArrayHeader(Vec::new(), 16)), "dc0010");
    assert_eq!(hex(&msgp::AppendArrayHeader(Vec::new(), 65536)), "dd00010000");
}

#[test]
fn bin_is_not_a_string_and_keys_accept_both() {
    let bin = msgp::AppendBytes(Vec::new(), b"ab");
    assert_eq!(msgp::ReadMapKeyZC(&bin).unwrap().0, b"ab");
    let st = msgp::AppendString(Vec::new(), "ab");
    assert!(msgp::ReadBytesBytes(&st).is_err(), "str is not bin");
    let mut into = [0u8; 3];
    assert!(msgp::ReadExactBytes(&bin, &mut into[..]).is_err(), "ReadExactBytes enforces the length");
    let mut into2 = [0u8; 2];
    assert!(msgp::ReadExactBytes(&bin, &mut into2[..]).unwrap().is_empty());
    assert_eq!(&into2, b"ab");
}

#[test]
fn non_utf8_strings_survive_the_raw_reader() {
    let raw = [0xa3, 0xff, 0xfe, 0x41];
    let (v, rest) = msgp::ReadStringBytesRaw(&raw).unwrap();
    assert_eq!((v, rest.len()), (vec![0xff, 0xfe, 0x41], 0));
    assert_eq!(msgp::AppendStringFromBytes(Vec::new(), &[0xff, 0xfe, 0x41]), raw);
}

#[test]
fn time_is_extension_5_with_go_zero_semantics() {
    // Go zero time: seconds -62135596800 = 0xFFFFFFF1886E0900, nanoseconds 0 (see the inventory / go-src fixtures).
    let zero = "c70c05fffffff1886e090000000000";
    assert_eq!(hex(&msgp::AppendTime(Vec::new(), msgp::goZeroTime())), zero);
    let epoch: s3lite_gostd::vendor::time::Time = Utc.timestamp_opt(0, 0).unwrap().into();
    assert_eq!(hex(&msgp::AppendTime(Vec::new(), epoch)), format!("c70c05{}", "00".repeat(12)));
    // The default Time is Go's zero time: it is written as the zero time and the unix epoch stays a real time.
    assert_eq!(hex(&msgp::AppendGoTime(Vec::new(), s3lite_gostd::vendor::time::Time::default())), zero);
    assert_eq!(hex(&msgp::AppendGoTime(Vec::new(), epoch)), format!("c70c05{}", "00".repeat(12)));
    let zero_bytes = hex_to_bytes(zero);
    let (t, rest) = msgp::ReadGoTimeBytes(&zero_bytes).unwrap();
    assert_eq!((t, rest.len()), (s3lite_gostd::vendor::time::Time::default(), 0));
    assert_eq!(msgp::ReadTimeBytes(&hex_to_bytes(zero)).unwrap().0, msgp::goZeroTime());
    // a real timestamp keeps seconds and nanoseconds: 1_700_000_000 = 0x6553F100, 123_456_789 = 0x075BCD15
    let ts: s3lite_gostd::vendor::time::Time = Utc.timestamp_opt(1_700_000_000, 123_456_789).unwrap().into();
    let b = msgp::AppendGoTime(Vec::new(), ts);
    assert_eq!(hex(&b), "c70c0500000000" .to_string() + "6553f100" + "075bcd15");
    assert_eq!(msgp::ReadGoTimeBytes(&b).unwrap().0, ts);
    // other extension types are rejected
    assert!(msgp::ReadTimeBytes(&hex_to_bytes("c70c06000000000000000000000000")).is_err());
}

fn hex_to_bytes(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

#[test]
fn floats_and_bools_and_nil() {
    assert_eq!(hex(&msgp::AppendFloat64(Vec::new(), 1.5)), "cb3ff8000000000000");
    assert_eq!(hex(&msgp::AppendFloat32(Vec::new(), 1.5)), "ca3fc00000");
    assert_eq!(msgp::ReadFloat64Bytes(&hex_to_bytes("ca3fc00000")).unwrap().0, 1.5, "float32 widens");
    assert_eq!(hex(&msgp::AppendBool(Vec::new(), true)), "c3");
    assert_eq!(hex(&msgp::AppendNil(Vec::new())), "c0");
    assert!(msgp::IsNil(&[0xc0]) && !msgp::IsNil(&[0x00]) && !msgp::IsNil(&[]));
}

#[test]
fn skip_handles_every_family() {
    let mut b = Vec::new();
    b = msgp::AppendMapHeader(b, 2);
    b = msgp::AppendString(b, "a");
    b = msgp::AppendArrayHeader(b, 3);
    b = msgp::AppendInt64(b, -5);
    b = msgp::AppendBytes(b, b"xyz");
    b = msgp::AppendTime(b, msgp::goZeroTime());
    b = msgp::AppendString(b, "f");
    b = msgp::AppendFloat64(b, 2.0);
    let n = b.len();
    b.extend_from_slice(&[0xc3]);
    let rest = msgp::Skip(&b).unwrap();
    assert_eq!(rest, &[0xc3], "Skip consumed exactly the first object (len {})", n);
    assert!(msgp::Skip(&b[..n - 1]).is_err(), "truncated input is an error");
}

#[test]
fn nilable_tracks_go_nil_semantics() {
    let mut v: msgp::Nilable<Vec<u8>> = Default::default();
    assert!(v.is_nil() && v.is_empty());
    v.push(1);
    assert!(!v.is_nil(), "append makes it non-nil");
    let mut e = msgp::Nilable::<Vec<u8>>::make();
    assert!(!e.is_nil() && e.is_empty());
    e.set_nil();
    assert!(e.is_nil());
    assert_eq!(msgp::Nilable::<Vec<u8>>::nil(), msgp::Nilable::<Vec<u8>>::make(), "equality ignores nil-ness");
}
