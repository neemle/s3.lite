//! The encoded words of user metadata: the B and Q encodings over UTF-8 and over another charset, the characters the Q encoding
//! escapes, and the bytes of a Go string that were stored as escapes.
use super::mime_words::{B_ENCODING, Q_ENCODING};

#[test]
fn a_charset_that_is_not_utf8_is_encoded_byte_by_byte_and_never_split() {
    assert_eq!(Q_ENCODING.encode_bytes("iso-8859-1", "é=x y".as_bytes()), "=?iso-8859-1?q?=C3=A9=3Dx_y?=");
    assert_eq!(B_ENCODING.encode_bytes("iso-8859-1", "é".as_bytes()), "=?iso-8859-1?b?w6k=?=");
    let long = "é".repeat(60);
    assert!(!B_ENCODING.encode_bytes("iso-8859-1", long.as_bytes()).contains(' '));
    assert!(!Q_ENCODING.encode_bytes("iso-8859-1", long.as_bytes()).contains(' '));
}

#[test]
fn the_characters_of_the_q_encoding_are_escaped_and_a_space_is_an_underscore() {
    assert_eq!(Q_ENCODING.encode_bytes("UTF-8", "é=?_ x".as_bytes()), "=?UTF-8?q?=C3=A9=3D=3F=5F_x?=");
    assert_eq!(Q_ENCODING.encode_bytes("UTF-8", b"plain text"), "plain text", "nothing to encode");
}

#[test]
fn a_long_value_is_split_into_words_that_keep_a_character_whole() {
    let long = "é".repeat(60);
    for encoder in [B_ENCODING, Q_ENCODING] {
        let words = encoder.encode_bytes("UTF-8", long.as_bytes());
        assert!(words.split(' ').count() > 1, "{words}");
        assert!(words.split(' ').all(|word| word.starts_with("=?UTF-8?") && word.ends_with("?=")), "{words}");
    }
    // a byte that is no UTF-8 is one unit of its own
    let broken: Vec<u8> = (0..100).map(|index| if index % 2 == 0 { 0xFF } else { b'a' }).collect();
    assert!(Q_ENCODING.encode_bytes("UTF-8", &broken).split(' ').count() > 1);
    assert!(B_ENCODING.encode_bytes("UTF-8", &broken).split(' ').count() > 1);
}

#[test]
fn the_bytes_of_a_reference_string_that_were_stored_as_escapes_are_restored_before_they_are_encoded() {
    // U+FDD0 followed by U+F700+byte stands for one byte that is no UTF-8; a doubled U+FDD0 is the character itself
    assert_eq!(Q_ENCODING.encode_wire_str("UTF-8", "\u{FDD0}\u{F7C3}\u{FDD0}\u{F7A9}"), "=?UTF-8?q?=C3=A9?=");
    assert_eq!(Q_ENCODING.encode_wire_str("UTF-8", "\u{FDD0}\u{FDD0}"), "=?UTF-8?q?=EF=B7=90?=");
    assert_eq!(Q_ENCODING.encode_wire_str("UTF-8", "\u{FDD0}x"), "=?UTF-8?q?=EF=B7=90x?=");
    assert_eq!(Q_ENCODING.encode_wire_str("UTF-8", "\u{FDD0}\u{F600}"), "=?UTF-8?q?=EF=B7=90=EF=98=80?=", "an escape out of range is left as it is");
}
