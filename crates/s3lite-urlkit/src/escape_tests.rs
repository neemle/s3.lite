//! Unit tests of the per-component percent escaping: what each component set keeps, the malformed-escape
//! checks (the host and zone rules of RFC 3986 included) and the two public unescapes.

use super::{
    EscapeError, Mode, check_escapes, escape, hex_value, host_char_ok, path_unescape, percent_ok, query_unescape, s3_escape,
    set_of, should_escape, unescape,
};

#[test]
fn each_component_keeps_exactly_its_own_set() {
    assert_eq!(escape("AZaz09-_.~", Mode::Query), "AZaz09-_.~");
    assert_eq!(escape("a b/c?d=e&f*", Mode::Query), "a+b%2Fc%3Fd%3De%26f%2A");
    assert_eq!(escape("a b/c?d=e&f*", Mode::Path), "a%20b/c%3Fd=e&f%2A");
    assert_eq!(escape("a b:c@d+e", Mode::UserPassword), "a%20b%3Ac%40d+e");
    assert_eq!(escape("a b/c?d=e&f*", Mode::Fragment), "a%20b/c?d=e&f*");
    assert_eq!(escape("a b:c[d]<>\"", Mode::Host), "a%20b:c[d]<>\"");
    assert_eq!(escape("a b:c[d]<>\"", Mode::Zone), "a%20b:c[d]<>\"");
}

#[test]
fn only_the_query_writes_a_space_as_a_plus() {
    assert_eq!(escape("a b", Mode::Query), "a+b");
    assert_eq!(escape("a b", Mode::Path), "a%20b");
    assert_eq!(escape(" ", Mode::Query), "+");
    assert_eq!(escape("", Mode::Query), "");
    assert_eq!(escape("", Mode::Host), "");
}

#[test]
fn a_non_ascii_rune_is_escaped_as_its_bytes() {
    assert_eq!(escape("\u{e9}", Mode::Query), "%C3%A9");
    assert_eq!(escape("\u{1F600}", Mode::Path), "%F0%9F%98%80");
    assert_eq!(s3_escape("\u{e9}\u{1F600}"), "%C3%A9%F0%9F%98%80");
}

#[test]
fn every_mode_has_a_set_of_its_own() {
    let text = "*?<>[]";
    for mode in [Mode::Path, Mode::Host, Mode::Zone, Mode::UserPassword, Mode::Query, Mode::Fragment] {
        assert_eq!(percent_encoding::utf8_percent_encode(text, set_of(mode)).to_string(), escape(text, mode));
    }
    assert_eq!(escape("*", Mode::Fragment), "*");
    assert_eq!(escape("*", Mode::Query), "%2A");
}

#[test]
fn should_escape_asks_the_byte_then_the_component_set() {
    assert!(should_escape(0x80, Mode::Path));
    assert!(should_escape(b' ', Mode::Query));
    assert!(should_escape(0x09, Mode::Path));
    assert!(should_escape(b'*', Mode::Query));
    assert!(!should_escape(b'*', Mode::Fragment));
    assert!(!should_escape(b'a', Mode::Query));
    assert!(!should_escape(b'/', Mode::Path));
}

#[test]
fn a_host_keeps_its_punctuation_and_nothing_else() {
    assert!(host_char_ok(b'a'));
    assert!(host_char_ok(b'['));
    assert!(host_char_ok(b'"'));
    assert!(!host_char_ok(b'?'));
    assert!(!host_char_ok(b' '));
}

#[test]
fn hex_value_reads_two_digits_or_refuses() {
    assert_eq!(hex_value(b"41"), Some(0x41));
    assert_eq!(hex_value(b"ff"), Some(0xff));
    assert_eq!(hex_value(b"zz"), None);
    assert_eq!(hex_value(b"4z"), None);
}

#[test]
fn a_percent_must_be_two_hex_digits() {
    assert_eq!(percent_ok("a%zzb", 1, Mode::Path), Err(EscapeError("%zz".to_string())));
    assert_eq!(percent_ok("a%", 1, Mode::Path), Err(EscapeError("%".to_string())));
    assert_eq!(percent_ok("a%4z", 1, Mode::Path), Err(EscapeError("%4z".to_string())));
    assert!(percent_ok("a%41b", 1, Mode::Path).is_ok());
}

#[test]
fn a_host_escapes_only_non_ascii_bytes() {
    assert_eq!(percent_ok("a%41b", 1, Mode::Host), Err(EscapeError("%41".to_string())));
    assert!(percent_ok("a%25b", 1, Mode::Host).is_ok());
    assert!(percent_ok("a%C3b", 1, Mode::Host).is_ok());
}

#[test]
fn a_zone_accepts_the_percent_that_starts_it_a_space_and_a_host_character() {
    assert!(percent_ok("a%25b", 1, Mode::Zone).is_ok());
    assert!(percent_ok("a%20b", 1, Mode::Zone).is_ok());
    assert!(percent_ok("a%41b", 1, Mode::Zone).is_ok());
    assert_eq!(percent_ok("a%3Fb", 1, Mode::Zone), Err(EscapeError("%3F".to_string())));
    assert_eq!(percent_ok("a%00b", 1, Mode::Zone), Err(EscapeError("%00".to_string())));
}

#[test]
fn check_escapes_walks_the_text_once_per_escape() {
    assert!(check_escapes("", Mode::Path).is_ok());
    assert!(check_escapes("plain", Mode::Path).is_ok());
    assert!(check_escapes("a%2Fb", Mode::Path).is_ok());
    assert_eq!(check_escapes("a%zz", Mode::Path), Err(EscapeError("%zz".to_string())));
    assert!(check_escapes("a%25[x]", Mode::Host).is_ok());
    assert_eq!(check_escapes("a%41", Mode::Host), Err(EscapeError("%41".to_string())));
    assert_eq!(check_escapes("a b", Mode::Host), Err(EscapeError(" ".to_string())));
    assert!(check_escapes("a\u{e9}", Mode::Host).is_ok());
}

#[test]
fn unescape_decodes_and_keeps_the_component_rules() {
    assert_eq!(unescape("a%20b+c%2F", Mode::Query).unwrap(), "a b c/");
    assert_eq!(unescape("plain", Mode::Query).unwrap(), "plain");
    assert_eq!(unescape("a+b", Mode::Path).unwrap(), "a+b");
    assert_eq!(unescape("", Mode::Path).unwrap(), "");
    assert_eq!(unescape("%7e%7E", Mode::Query).unwrap(), "~~");
    assert_eq!(unescape("%ff", Mode::Path).unwrap(), "\u{fffd}");
    assert_eq!(unescape("%C3%A9", Mode::Host).unwrap(), "\u{e9}");
}

#[test]
fn the_public_unescapes_report_the_offending_text() {
    assert_eq!(path_unescape("100%").unwrap_err().to_string(), "invalid URL escape \"%\"");
    assert_eq!(path_unescape("%4").unwrap_err().to_string(), "invalid URL escape \"%4\"");
    assert_eq!(path_unescape("%zz").unwrap_err().to_string(), "invalid URL escape \"%zz\"");
    assert_eq!(query_unescape("ab%g1cd").unwrap_err().to_string(), "invalid URL escape \"%g1\"");
    assert_eq!(query_unescape("%1g").unwrap_err().to_string(), "invalid URL escape \"%1g\"");
    assert_eq!(path_unescape("%\u{e9}\u{e9}").unwrap_err().to_string(), "invalid URL escape \"%\u{e9}\u{e9}\"");
    assert_eq!(query_unescape("a b").unwrap(), "a b");
    assert_eq!(path_unescape("a%20b+c%2f").unwrap(), "a b+c/");
}

#[test]
fn the_escape_error_is_a_value_that_survives_anyhow() {
    let error = path_unescape("%zz").unwrap_err().downcast::<EscapeError>().expect("an escape error");
    assert_eq!(error, EscapeError("%zz".to_string()));
    assert_eq!(error.clone().0, "%zz");
    assert_eq!(format!("{error:?}"), "EscapeError(\"%zz\")");
    assert_eq!(error.to_string(), "invalid URL escape \"%zz\"");
    assert_eq!(s3_escape("a b/c?d=e&f*"), "a+b%2Fc%3Fd%3De%26f%2A");
}
