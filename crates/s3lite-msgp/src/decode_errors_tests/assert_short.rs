use crate as msgp;
use s3lite_time::Timestamp;
use crate::decode_errors_tests::constants::{SHORT, SIGNED_INTEGERS, UNSIGNED_INTEGERS};

pub(super) fn message<T>(result: anyhow::Result<T>) -> String {
    match result {
        Ok(_) => panic!("expected an error"),
        Err(error) => error.to_string(),
    }
}

fn mistyped(method: &str, encoded: &str) -> String {
    format!("msgp: attempted to decode type {encoded:?} with method for {method:?}")
}

/// Every prefix of `encoded` that is cut short fails with the short bytes error; the whole input decodes.
#[track_caller]
pub(crate) fn assert_short_at_every_cut_with(encoded: &[u8], read: impl Fn(&[u8]) -> anyhow::Result<()>) {
    for cut in 0..encoded.len() {
        assert_eq!(message(read(&encoded[..cut])), SHORT, "cut at {cut} of {encoded:02x?}");
    }
    assert!(read(encoded).is_ok(), "the whole input decodes: {encoded:02x?}");
}

#[test]
fn the_error_names_the_type_the_marker_starts() {
    let cases: &[(u8, &str)] = &[
        (0x01, "int"),
        (0xd0, "int"),
        (0xe0, "int"),
        (0x80, "map"),
        (0xdf, "map"),
        (0x90, "array"),
        (0xdd, "array"),
        (0xa0, "str"),
        (0xdb, "str"),
        (0xc4, "bin"),
        (0xc7, "ext"),
        (0xd8, "ext"),
        (0xca, "float32"),
        (0xcb, "float64"),
        (0xcf, "uint"),
        (0xc2, "bool"),
        (0xc1, "<invalid>"),
    ];
    for (marker, name) in cases {
        let error = msgp::read_nil_bytes(&[*marker]).unwrap_err();
        assert_eq!(error.to_string(), mistyped("nil", name), "marker 0x{marker:02x}");
    }
    assert_eq!(message(msgp::read_bool_bytes(&[0xc0])), mistyped("bool", "nil"));
}

fn assert_structure_readers_report_their_type() {
    assert_eq!(message(msgp::read_map_header_bytes(&[0x01])), mistyped("map", "int"));
    assert_eq!(message(msgp::read_array_header_bytes(&[0x01])), mistyped("array", "int"));
    assert_eq!(message(msgp::read_string_bytes(&[0x01])), mistyped("str", "int"));
    assert_eq!(message(msgp::read_map_key_zc(&[0x00])), mistyped("str", "int"));
    assert_eq!(message(msgp::read_bytes_zc(&[0xa0])), mistyped("bin", "str"));
    assert_eq!(message(msgp::read_bytes_header(&[0x00])), mistyped("bin", "int"));
}

fn assert_scalar_readers_report_their_type() {
    assert_eq!(message(msgp::read_int64_bytes(&[0xa0])), mistyped("int", "str"));
    assert_eq!(message(msgp::read_uint64_bytes(&[0xc0])), mistyped("uint", "nil"));
    assert_eq!(message(msgp::read_float64_bytes(&[0xc0])), mistyped("float64", "nil"));
    assert_eq!(message(msgp::read_float32_bytes(&[0xcb, 0, 0, 0, 0, 0, 0, 0, 0])), mistyped("float32", "float64"));
    assert_eq!(message(msgp::read_time_bytes(&[0xd4; 15])), mistyped("time.Time", "ext"));
}

fn assert_markers_below_a_family_do_not_wrap_around() {
    // a marker below the first wide marker of a family must not wrap around into it
    assert_eq!(message(msgp::read_bytes_header(&[0xc3])), mistyped("bin", "bool"));
    assert_eq!(message(msgp::read_map_header_bytes(&[0x90])), mistyped("map", "array"));
    assert_eq!(message(msgp::read_array_header_bytes(&[0xdb])), mistyped("array", "str"));
    assert!(msgp::read_nil_bytes(&[0xc0]).unwrap().is_empty());
}

#[test]
fn every_reader_reports_its_own_type_in_the_error() {
    assert_structure_readers_report_their_type();
    assert_scalar_readers_report_their_type();
    assert_markers_below_a_family_do_not_wrap_around();
}

fn assert_collection_headers_of_every_width() {
    assert_eq!(msgp::read_map_header_bytes(&[0x80]).unwrap(), (0, &[][..]));
    assert_eq!(msgp::read_map_header_bytes(&[0xde, 0x00, 0x01, 0xc0, 0xc0]).unwrap(), (1, &[0xc0, 0xc0][..]));
    assert_eq!(msgp::read_map_header_bytes(&[0xdf, 0, 0, 0, 1, 0xc0, 0xc0]).unwrap(), (1, &[0xc0, 0xc0][..]));
    assert_eq!(msgp::read_array_header_bytes(&[0x91, 0xc0]).unwrap(), (1, &[0xc0][..]));
    assert_eq!(msgp::read_array_header_bytes(&[0xdc, 0x00, 0x01, 0xc0]).unwrap(), (1, &[0xc0][..]));
    assert_eq!(msgp::read_array_header_bytes(&[0xdd, 0, 0, 0, 1, 0xc0]).unwrap(), (1, &[0xc0][..]));
}

fn assert_collection_headers_cut_short() {
    assert_short_at_every_cut!(&[0xde, 0x00, 0x00], msgp::read_map_header_bytes);
    assert_short_at_every_cut!(&[0xdf, 0, 0, 0, 0], msgp::read_map_header_bytes);
    assert_short_at_every_cut!(&[0xdc, 0x00, 0x00], msgp::read_array_header_bytes);
    assert_short_at_every_cut!(&[0xdd, 0, 0, 0, 0], msgp::read_array_header_bytes);
}

fn assert_counts_larger_than_the_bytes_are_short() {
    // a count larger than the bytes behind it: callers size collections from the count
    let map_headers: [&[u8]; 3] = [&[0xdf, 0xff, 0xff, 0xff, 0xff], &[0xde, 0xff, 0xff], &[0x81, 0xc0]];
    for header in map_headers {
        assert_eq!(message(msgp::read_map_header_bytes(header)), SHORT, "{header:02x?}");
    }
    let array_headers: [&[u8]; 3] = [&[0xdd, 0xff, 0xff, 0xff, 0xff], &[0xdc, 0xff, 0xff], &[0x92, 0xc0]];
    for header in array_headers {
        assert_eq!(message(msgp::read_array_header_bytes(header)), SHORT, "{header:02x?}");
    }
}

#[test]
fn collection_headers_of_every_width_and_the_bounded_count() {
    assert_collection_headers_of_every_width();
    assert_collection_headers_cut_short();
    assert_counts_larger_than_the_bytes_are_short();
}

fn assert_str_length_header_reads(encoded: &[u8]) {
    assert_eq!(msgp::read_map_key_zc(encoded).unwrap(), (&b"x"[..], &[][..]), "{encoded:02x?}");
    assert_short_at_every_cut!(encoded, msgp::read_map_key_zc);
    assert_eq!(msgp::read_string_bytes(encoded).unwrap().0, "x");
}

fn assert_bin_length_header_reads(encoded: &[u8], header_len: usize) {
    assert_short_at_every_cut!(encoded, msgp::read_bytes_zc);
    assert_eq!(msgp::read_bytes_zc(encoded).unwrap(), (&b"x"[..], &[][..]));
    assert_eq!(msgp::read_bytes_bytes(encoded).unwrap(), (b"x".to_vec(), &[][..]));
    assert_eq!(msgp::read_bytes_header(&encoded[..header_len]).unwrap(), (1, &[][..]));
    // the str readers take a bin object as well (map keys written as bin)
    assert_eq!(msgp::read_map_key_zc(encoded).unwrap().0, b"x");
    assert_short_at_every_cut!(encoded, msgp::read_map_key_zc);
}

fn assert_read_exact_bytes() {
    assert_eq!(message(msgp::read_exact_bytes(&[0xc4, 2, 1, 2], &mut [0u8; 3])), "msgp: wanted array of size 3; got 2");
    let mut into = [0u8; 2];
    assert!(msgp::read_exact_bytes(&[0xc4, 2, 1, 2, 0xc0], &mut into).unwrap() == [0xc0]);
    assert_eq!(into, [1, 2]);
    assert!(msgp::read_exact_bytes(&[0xa0], &mut into).is_err());
}

#[test]
fn length_headers_and_bodies_of_str_and_bin() {
    let strs: [&[u8]; 4] = [&[0xa1, b'x'], &[0xd9, 1, b'x'], &[0xda, 0, 1, b'x'], &[0xdb, 0, 0, 0, 1, b'x']];
    for encoded in strs {
        assert_str_length_header_reads(encoded);
    }
    let bins: [(&[u8], usize); 3] = [(&[0xc4, 1, b'x'], 2), (&[0xc5, 0, 1, b'x'], 3), (&[0xc6, 0, 0, 0, 1, b'x'], 5)];
    for (encoded, header_len) in bins {
        assert_bin_length_header_reads(encoded, header_len);
    }
    assert_read_exact_bytes();
}

#[test]
fn a_bool_is_one_of_two_markers() {
    assert_eq!(msgp::read_bool_bytes(&[0xc3, 0xc0]).unwrap(), (true, &[0xc0][..]));
    assert_eq!(msgp::read_bool_bytes(&[0xc2]).unwrap(), (false, &[][..]));
    assert_eq!(message(msgp::read_bool_bytes(&[])), SHORT);
    assert_eq!(message(msgp::read_nil_bytes(&[])), SHORT);
}

fn assert_signed_integer_reads_back(encoded: &[u8], want: i64) {
    assert_eq!(msgp::read_int64_bytes(encoded).unwrap(), (want, &[][..]), "{encoded:02x?}");
    assert_eq!(msgp::read_int_bytes(encoded).unwrap().0, want);
    assert_eq!(msgp::read_duration_bytes(encoded).unwrap().0, want);
    assert_short_at_every_cut!(encoded, msgp::read_int64_bytes);
}

fn assert_unsigned_integer_reads_back(encoded: &[u8], want: u64) {
    assert_eq!(msgp::read_uint64_bytes(encoded).unwrap(), (want, &[][..]), "{encoded:02x?}");
    assert_eq!(msgp::read_uint_bytes(encoded).unwrap().0, want);
    assert_short_at_every_cut!(encoded, msgp::read_uint64_bytes);
}

fn assert_narrow_integers_read_back() {
    assert_eq!(msgp::read_int32_bytes(&[0xd2, 0x80, 0, 0, 0]).unwrap().0, i32::MIN);
    assert_eq!(msgp::read_uint32_bytes(&[0xce, 0xff, 0xff, 0xff, 0xff]).unwrap().0, u32::MAX);
    assert_eq!(msgp::read_uint8_bytes(&[0xcc, 0xff]).unwrap().0, 255);
}

#[test]
fn integers_of_every_encoding_and_width_read_back() {
    for (encoded, want) in SIGNED_INTEGERS {
        assert_signed_integer_reads_back(encoded, *want);
    }
    for (encoded, want) in UNSIGNED_INTEGERS {
        assert_unsigned_integer_reads_back(encoded, *want);
    }
    assert_narrow_integers_read_back();
}

fn assert_overflow_messages() {
    assert_eq!(message(msgp::read_int64_bytes(&[0xcf, 0x80, 0, 0, 0, 0, 0, 0, 0])), "msgp: -9223372036854775808 overflows int64");
    assert_eq!(message(msgp::read_int32_bytes(&[0xd3, 0, 0, 0, 1, 0, 0, 0, 0])), "msgp: 4294967296 overflows int32");
    assert_eq!(message(msgp::read_int32_bytes(&[0xd3, 0xff, 0xff, 0xff, 0xfe, 0xff, 0xff, 0xff, 0xff])), "msgp: -4294967297 overflows int32");
    assert_eq!(message(msgp::read_uint32_bytes(&[0xcf, 0, 0, 0, 1, 0, 0, 0, 0])), "msgp: 4294967296 overflows uint32");
    assert_eq!(message(msgp::read_uint8_bytes(&[0xcd, 0x01, 0x00])), "msgp: 256 overflows uint8");
}

fn assert_negative_to_unsigned_messages() {
    assert_eq!(message(msgp::read_uint64_bytes(&[0xff])), "msgp: attempted to cast int -1 to unsigned");
    assert_eq!(message(msgp::read_uint64_bytes(&[0xd0, 0x80])), "msgp: attempted to cast int -128 to unsigned");
    assert_eq!(message(msgp::read_uint8_bytes(&[0xe0])), "msgp: attempted to cast int -32 to unsigned");
    for result in [message(msgp::read_uint32_bytes(&[])), message(msgp::read_uint8_bytes(&[])), message(msgp::read_int32_bytes(&[]))] {
        assert_eq!(result, SHORT);
    }
}

#[test]
fn integers_that_do_not_fit_are_overflow_errors() {
    assert_overflow_messages();
    assert_negative_to_unsigned_messages();
}

fn assert_floats_read_back() {
    assert_eq!(msgp::read_float64_bytes(&[0xcb, 0x3f, 0xf8, 0, 0, 0, 0, 0, 0]).unwrap(), (1.5, &[][..]));
    assert_eq!(msgp::read_float64_bytes(&[0xca, 0x3f, 0xc0, 0, 0]).unwrap(), (1.5, &[][..]));
    assert_eq!(msgp::read_float32_bytes(&[0xca, 0x3f, 0xc0, 0, 0]).unwrap(), (1.5, &[][..]));
}

fn assert_floats_cut_short() {
    assert_short_at_every_cut!(&[0xcb, 0x3f, 0xf8, 0, 0, 0, 0, 0, 0], msgp::read_float64_bytes);
    assert_short_at_every_cut!(&[0xca, 0x3f, 0xc0, 0, 0], msgp::read_float64_bytes);
    assert_short_at_every_cut!(&[0xca, 0x3f, 0xc0, 0, 0], msgp::read_float32_bytes);
}

#[test]
fn floats_widen_and_cut_short() {
    assert_floats_read_back();
    assert_floats_cut_short();
}

#[test]
fn a_time_needs_the_12_byte_extension_5_and_a_valid_instant() {
    let valid = msgp::append_wire_time(Vec::new(), Timestamp::from_secs_nanos(1_700_000_000, 5));
    assert_short_at_every_cut!(&valid, msgp::read_time_bytes);
    assert_eq!(msgp::read_wire_time_bytes(&valid).unwrap().0, Timestamp::from_secs_nanos(1_700_000_000, 5));
    for (index, wrong) in [(0, 0xc8), (1, 11), (2, 6)] {
        let mut bytes = valid.clone();
        bytes[index] = wrong;
        assert!(message(msgp::read_time_bytes(&bytes)).starts_with("msgp: attempted to decode type"), "byte {index}");
    }
    // seconds beyond what chrono represents
    let mut bytes = valid;
    bytes[3..11].copy_from_slice(&i64::MAX.to_be_bytes());
    assert_eq!(message(msgp::read_time_bytes(&bytes)), "msgp: invalid time");
}
