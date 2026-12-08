//! The conversions and the name rules of the request decoder, and the texts of its errors.
use super::decoder::XmlErr;
use super::names::{is_in_character_range, is_name, is_name_byte};
use super::numparse::{parse_bool, parse_uint64, quote};

#[test]
fn quoting_follows_strconv() {
    assert_eq!(quote("plain \u{e9}"), "\"plain \u{e9}\"");
    assert_eq!(quote("a\"b\\c"), "\"a\\\"b\\\\c\"");
    assert_eq!(quote("\u{7}\u{8}\u{c}\n\r\t\u{b}"), "\"\\a\\b\\f\\n\\r\\t\\v\"");
    assert_eq!(quote("\u{1}\u{7f}"), "\"\\x01\\x7f\"");
    assert_eq!(quote("\u{85}"), "\"\\u0085\"");
}

#[test]
fn booleans_are_read_like_strconv() {
    for text in ["1", "t", "T", "TRUE", "true", "True"] {
        assert!(parse_bool(text).unwrap(), "{text}");
    }
    for text in ["0", "f", "F", "FALSE", "false", "False"] {
        assert!(!parse_bool(text).unwrap(), "{text}");
    }
    assert_eq!(parse_bool("yes").unwrap_err().to_string(), "strconv.ParseBool: parsing \"yes\": invalid syntax");
}

#[test]
fn unsigned_integers_are_read_like_strconv() {
    assert_eq!(parse_uint64("0").unwrap(), 0);
    assert_eq!(parse_uint64("18446744073709551615").unwrap(), u64::MAX);
    assert_eq!(parse_uint64("18446744073709551616").unwrap_err().to_string(), "strconv.ParseUint: parsing \"18446744073709551616\": value out of range");
    assert_eq!(parse_uint64("99999999999999999999x").unwrap_err().to_string(), "strconv.ParseUint: parsing \"99999999999999999999x\": value out of range");
    for text in ["", "-1", "1x", "+1", "\u{ff11}"] {
        assert!(parse_uint64(text).unwrap_err().to_string().ends_with("invalid syntax"), "{text:?}");
    }
}

#[test]
fn names_follow_the_xml_production() {
    assert!(is_name(b"Expression"));
    assert!(is_name(b"_a-b.c:d1"));
    assert!(is_name("\u{e9}l\u{e9}ment".as_bytes()));
    for bad in [&b""[..], b"1a", b"-a", b"a b", b"a\xff", "a\u{10000}".as_bytes(), "\u{2603}".as_bytes()] {
        assert!(!is_name(bad), "{bad:?}");
    }
    assert!(is_name_byte(b'a') && is_name_byte(b'9') && is_name_byte(b'_') && is_name_byte(b':') && is_name_byte(b'.') && is_name_byte(b'-'));
    assert!(!is_name_byte(b' ') && !is_name_byte(b'<') && !is_name_byte(0x80));
}

#[test]
fn only_the_characters_of_the_char_production_are_allowed() {
    for code in [0x09, 0x0A, 0x0D, 0x20, 0xD7FF, 0xE000, 0xFFFD, 0x10000, 0x10FFFF] {
        assert!(is_in_character_range(code), "{code:#x}");
    }
    for code in [0x00, 0x08, 0x0B, 0x1F, 0xD800, 0xFFFE, 0x110000] {
        assert!(!is_in_character_range(code), "{code:#x}");
    }
}

#[test]
fn errors_are_worded_like_the_reference_and_convert_to_the_errors_of_the_port() {
    assert_eq!(XmlErr::Eof.to_string(), "EOF");
    assert_eq!(XmlErr::Syntax { msg: "unexpected EOF".to_string(), line: 3 }.to_string(), "XML syntax error on line 3: unexpected EOF");
    assert_eq!(XmlErr::Other("exceeded max depth".to_string()).to_string(), "exceeded max depth");
    assert!(XmlErr::Eof.is_eof());
    assert!(!XmlErr::Other(String::new()).is_eof());
    assert_eq!(anyhow::Error::from(XmlErr::Eof).to_string(), "EOF");
    assert_eq!(anyhow::Error::from(XmlErr::Other("boom".to_string())).to_string(), "boom");
    let syntax = anyhow::Error::from(XmlErr::Syntax { msg: "bad".to_string(), line: 7 });
    assert!(s3lite_errkit::find::<_, s3lite_xmlio::SyntaxError>(&syntax).is_some());
}
