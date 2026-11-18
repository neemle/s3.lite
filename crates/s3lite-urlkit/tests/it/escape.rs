use s3lite_urlkit::{path_unescape, query_unescape, s3_escape, EscapeError};

#[test]
fn s3_escape_keeps_only_the_unreserved_characters() {
    assert_eq!(s3_escape("AZaz09-_.~"), "AZaz09-_.~");
    assert_eq!(s3_escape("a b/c?d=e&f*"), "a+b%2Fc%3Fd%3De%26f%2A");
    assert_eq!(s3_escape("\u{e9}\u{1F600}"), "%C3%A9%F0%9F%98%80");
    assert_eq!(s3_escape(""), "");
}

#[test]
fn query_unescape_turns_plus_into_space() {
    assert_eq!(query_unescape("a%20b+c%2F").unwrap(), "a b c/");
    assert_eq!(query_unescape("plain").unwrap(), "plain");
    assert_eq!(query_unescape("%7e%7E").unwrap(), "~~");
}

#[test]
fn path_unescape_keeps_plus_and_replaces_invalid_utf8() {
    assert_eq!(path_unescape("a%20b+c%2f").unwrap(), "a b+c/");
    assert_eq!(path_unescape("").unwrap(), "");
    assert_eq!(path_unescape("%ff").unwrap(), "\u{fffd}");
}

fn escape_error(error: anyhow::Error) -> EscapeError {
    error.downcast::<EscapeError>().expect("an escape error")
}

#[test]
fn malformed_escapes_report_the_offending_text() {
    assert_eq!(path_unescape("100%").unwrap_err().to_string(), "invalid URL escape \"%\"");
    assert_eq!(path_unescape("%4").unwrap_err().to_string(), "invalid URL escape \"%4\"");
    assert_eq!(path_unescape("%zz").unwrap_err().to_string(), "invalid URL escape \"%zz\"");
    assert_eq!(query_unescape("ab%g1cd").unwrap_err().to_string(), "invalid URL escape \"%g1\"");
    assert_eq!(query_unescape("%1g").unwrap_err().to_string(), "invalid URL escape \"%1g\"");
    assert_eq!(path_unescape("%\u{e9}\u{e9}").unwrap_err().to_string(), "invalid URL escape \"%\u{e9}\u{e9}\"");
}

#[test]
fn the_escape_error_is_a_value() {
    let error = escape_error(path_unescape("%zz").unwrap_err());
    assert_eq!(error, EscapeError("%zz".to_string()));
    assert_eq!(error.clone().0, "%zz");
    assert!(format!("{error:?}").contains("%zz"));
}
