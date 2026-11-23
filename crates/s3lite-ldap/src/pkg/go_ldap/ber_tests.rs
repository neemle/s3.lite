use crate::pkg::go_ldap::compile_filter::decode_escaped_symbols;
use crate::pkg::go_ldap::decode_enc::enc_len;
use crate::pkg::go_ldap::constants_application::TAG_ENUMERATED;
use crate::pkg::go_ldap::constants_application::TAG_INTEGER;
use crate::pkg::go_ldap::decode_enc::concat;
use crate::pkg::go_ldap::decode_enc::decode_elem;
use crate::pkg::go_ldap::decode_enc::decode_rune;
use crate::pkg::go_ldap::decode_enc::enc_bool;
use crate::pkg::go_ldap::decode_enc::enc_int;
use crate::pkg::go_ldap::decode_enc::enc_octets;
use crate::pkg::go_ldap::decode_enc::tlv;
use crate::pkg::go_ldap::compile_filter::hex_pair;
// Unit tests of the BER helpers (child module of part_04_ber.rs: they reach its private items).
use super::*;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|x| format!("{:02x}", x)).collect()
}

#[test]
fn lengths_use_the_short_form_below128() {
    for (n, want) in [(0usize, "00"), (1, "01"), (127, "7f"), (128, "8180"), (255, "81ff"), (256, "820100"), (65535, "82ffff"), (65536, "83010000"), (1 << 24, "8401000000")] {
        let mut out = Vec::new();
        enc_len(&mut out, n);
        assert_eq!(hex(&out), want, "length {}", n);
    }
}

#[test]
fn tlv_prepends_tag_and_length() {
    assert_eq!(hex(&tlv(0x04, b"abc")), "0403616263");
    assert_eq!(hex(&tlv(0x30, &[])), "3000");
    let big = tlv(0x04, &vec![7u8; 300]);
    assert_eq!(hex(&big[..4]), "0482012c");
    assert_eq!(big.len(), 304);
    assert_eq!(hex(&enc_octets(0x80, b"x")), "800178");
    assert_eq!(hex(&concat(&[vec![1, 2], vec![], vec![3]])), "010203");
}

#[test]
fn integers_are_minimal_twos_complement() {
    let cases: [(i64, &str); 13] = [
        (0, "020100"),
        (1, "020101"),
        (127, "02017f"),
        (128, "02020080"),
        (255, "020200ff"),
        (256, "02020100"),
        (32768, "0203008000"),
        (-1, "0201ff"),
        (-128, "020180"),
        (-129, "0202ff7f"),
        (-256, "0202ff00"),
        (i64::MAX, "02087fffffffffffffff"),
        (i64::MIN, "02088000000000000000"),
    ];
    for (input, want) in cases {
        assert_eq!(hex(&enc_int(TAG_INTEGER, input)), want, "{}", input);
        let enc = enc_int(TAG_INTEGER, input);
        let (element, rest) = decode_elem(&enc).unwrap();
        assert!(rest.is_empty());
        assert_eq!(element.int().unwrap(), input, "round trip of {}", input);
    }
    assert_eq!(hex(&enc_int(TAG_ENUMERATED, 2)), "0a0102");
    assert_eq!(hex(&enc_bool(true)), "0101ff");
    assert_eq!(hex(&enc_bool(false)), "010100");
}

#[test]
fn integer_elements_have_one_to_eight_bytes() {
    assert!(Elem { tag: 2, content: &[] }.int().is_err());
    assert!(Elem { tag: 2, content: &[0; 9] }.int().is_err());
    assert_eq!(Elem { tag: 2, content: &[0x80] }.int().unwrap(), -128);
    assert_eq!(Elem { tag: 2, content: &[0x00, 0x80] }.int().unwrap(), 128);
    assert_eq!(Elem { tag: 2, content: &[0xff; 8] }.int().unwrap(), -1);
    assert_eq!(Elem { tag: 4, content: "caf\u{e9}".as_bytes() }.string(), "caf\u{e9}");
    assert_eq!(Elem { tag: 4, content: &[0xff, b'a'] }.string(), "\u{fffd}a", "invalid UTF-8 is replaced");
}

#[test]
fn decoding_stops_at_malformed_input() {
    let ok = tlv(0x30, &concat(&[tlv(0x04, b"a"), tlv(0x04, b"b")]));
    let (top, rest) = decode_elem(&ok).unwrap();
    assert!(rest.is_empty());
    let kids = top.children().unwrap();
    assert_eq!(kids.iter().map(super::Elem::string).collect::<Vec<_>>(), vec!["a", "b"]);
    let mut two = ok.clone();
    two.extend_from_slice(&[0x05, 0x00]);
    let (_, rest) = decode_elem(&two).unwrap();
    assert_eq!(rest, &[0x05, 0x00], "the remainder is handed back");

    for (input, want) in [
        (&[][..], "ber: short buffer"),
        (&[0x04][..], "ber: short buffer"),
        (&[0x1f, 0x01, 0x00][..], "ber: multi-byte tags are not supported"),
        (&[0x04, 0x80][..], "ber: unsupported length encoding"),
        (&[0x04, 0x85, 0, 0, 0, 0, 1][..], "ber: unsupported length encoding"),
        (&[0x04, 0x82, 0x01][..], "ber: unsupported length encoding"),
        (&[0x04, 0x05, 0x41][..], "ber: truncated element"),
        (&[0x04, 0x82, 0x01, 0x00, 0x41][..], "ber: truncated element"),
    ] {
        assert_eq!(decode_elem(input).unwrap_err().to_string(), want, "{:02x?}", input);
    }
    let long = tlv(0x04, &vec![1u8; 200]);
    assert_eq!(decode_elem(&long).unwrap().0.content.len(), 200, "long form lengths decode");
    let broken = Elem { tag: 0x30, content: &[0x04, 0x05, 0x41] };
    assert!(broken.children().is_err());
}

#[test]
fn runes_are_decoded_by_byte_offset() {
    assert_eq!(decode_rune("a\u{e9}", 0), ('a', 1));
    assert_eq!(decode_rune("a\u{e9}", 1), ('\u{e9}', 2));
    assert_eq!(decode_rune("a\u{e9}", 3), ('\u{fffd}', 0), "the end of the string");
    assert_eq!(decode_rune("a\u{e9}", 2), ('\u{fffd}', 0), "inside a multi-byte rune");
    assert_eq!(decode_rune("a", 9), ('\u{fffd}', 0), "beyond the end");
}

#[test]
fn hex_pairs_name_the_first_bad_byte() {
    assert_eq!(hex_pair(b'4', b'1').unwrap(), 0x41);
    assert_eq!(hex_pair(b'F', b'f').unwrap(), 0xff);
    for (high, low, shown) in [(b'g', b'1', "U+0067 'g'"), (b'1', b'g', "U+0067 'g'"), (b'z', b'z', "U+007A 'z'"), (0x01, b'0', "U+0001"), (b'0', 0xe9, "U+00E9"), (0x7f, b'0', "U+007F")] {
        let error = hex_pair(high, low).unwrap_err().to_string();
        assert!(error.ends_with(&format!("invalid byte: {}", shown)), "{}", error);
    }
}

#[test]
fn escaped_symbols_are_decoded_bytewise() {
    assert_eq!(decode_escaped_symbols("a\\2ab\\C3\\a9").unwrap(), b"a*b\xc3\xa9".to_vec());
    assert_eq!(decode_escaped_symbols("plain \u{e9}").unwrap(), "plain \u{e9}".as_bytes().to_vec());
    assert_eq!(decode_escaped_symbols("").unwrap(), Vec::<u8>::new());
    assert!(decode_escaped_symbols("\\").unwrap_err().to_string().ends_with("EOF"));
    assert!(decode_escaped_symbols("\\a").unwrap_err().to_string().ends_with("missing characters for escape in filter"));
    assert!(decode_escaped_symbols("\\xx").is_err());
}
