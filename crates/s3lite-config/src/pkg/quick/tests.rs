//! Unit tests of the private helpers of `quick`: the syntax error line, the Go spelling of OS errors and the type names.
use super::*;
use serde_json::json;

const LONG_LINE: &[u8] = b"{\"key\": \"a very long value that does not fit a short terminal\",}";

#[test]
fn terminal_columns_are_available_for_successful_nonzero_sizes() {
    assert_eq!(terminal_columns(0, 132), Some(132));
    assert_eq!(terminal_columns(0, 0), None);
    assert_eq!(terminal_columns(-1, 0), None);
}

#[test]
fn the_syntax_error_line_is_cut_to_the_terminal_width() {
    let end = LONG_LINE.len() as i64;
    // 13 columns go to the line number and the marker: a 20 column terminal keeps the last 7 bytes of the line
    assert_eq!(format_json_syntax_error_width(LONG_LINE, end, Some(20)), "    1: inal\",}  <<<<");
    // an unknown width counts as 25 columns
    assert_eq!(format_json_syntax_error_width(LONG_LINE, end, None), "    1:  terminal\",}  <<<<");
}

#[test]
fn a_wide_or_a_tiny_terminal_shows_the_whole_line() {
    let end = LONG_LINE.len() as i64;
    let whole = format!("    1: {}  <<<<", String::from_utf8_lossy(LONG_LINE));
    assert_eq!(format_json_syntax_error_width(LONG_LINE, end, Some(500)), whole, "the line fits");
    assert_eq!(format_json_syntax_error_width(LONG_LINE, end, Some(10)), whole, "no room for the line at all");
}

#[test]
fn carriage_returns_end_the_line_and_newlines_restart_it() {
    assert_eq!(format_json_syntax_error_width(b"a\r\nbbb", 6, None), "    1: a  <<<<");
    assert_eq!(format_json_syntax_error_width(b"a\nbb\nccc", 8, None), "    3: ccc  <<<<");
    assert_eq!(format_json_syntax_error_width(b"a\n\tb\n", 4, None), "    2:  \tb  <<<<", "a tab is written as a space and a tab");
    assert_eq!(format_json_syntax_error_width(b"abc", 0, None), "    1:   <<<<", "nothing is read before offset 0");
}

#[test]
fn the_offset_of_a_syntax_error_counts_the_bytes_read_up_to_the_offending_one() {
    let offset = |text: &[u8]| {
        let error = serde_json::from_slice::<serde_json::Value>(text).unwrap_err();
        json_offset(text, &error)
    };
    assert_eq!(offset(b"{\"a\":1,}"), 8);
    assert_eq!(offset(b"{\"a\": "), 6, "an unexpected end is the length of the input");
    assert_eq!(offset(b""), 0);
}

#[test]
fn os_errors_read_like_go() {
    assert_eq!(go_error_text(&std::io::Error::from(std::io::ErrorKind::NotFound)), "no such file or directory");
    assert_eq!(go_error_text(&std::io::Error::from(std::io::ErrorKind::PermissionDenied)), "permission denied");
    assert_eq!(go_error_text(&std::io::Error::from_raw_os_error(21)), "is a directory");
    assert_eq!(go_error_text(&std::io::Error::other("Éclair burnt")), "éclair burnt");
    assert_eq!(go_error_text(&std::io::Error::other("")), "");
    let error = go_open_error("/x/y", std::io::Error::from(std::io::ErrorKind::PermissionDenied));
    assert_eq!(error.to_string(), "open /x/y: permission denied");
    assert_eq!(error.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::PermissionDenied);
}

#[test]
fn etcd_errors_name_the_endpoints() {
    let endpoints = vec!["http://a:2379".to_string(), "http://b:2379".to_string()];
    let deadline = etcd_error_for(&endpoints, &anyhow!("context deadline exceeded"));
    assert_eq!(deadline.to_string(), "etcd setup is unreachable, please check your endpoints [http://a:2379 http://b:2379]");
    let other = etcd_error_for(&endpoints[..1], &anyhow!("denied"));
    assert_eq!(other.to_string(), "unexpected error denied returned by etcd setup, please check your endpoints [http://a:2379]");
}

#[test]
fn the_struct_name_is_the_last_path_segment() {
    struct Sample;
    assert_eq!(go_struct_name::<Sample>(), "Sample");
    assert_eq!(go_struct_name::<Vec<String>>(), "String", "a generic type names its last argument");
    assert_eq!(go_struct_name::<u8>(), "u8");
}

#[test]
fn only_an_object_with_a_string_version_passes_the_check() {
    assert!(check_version(&json!({"version": "1", "more": 2}), "Cfg").is_ok());
    assert_eq!(check_version(&json!([1]), "Cfg").unwrap_err().to_string(), "interface must be struct type");
    assert_eq!(check_version(&json!({"name": "x"}), "Cfg").unwrap_err().to_string(), "struct \u{2018}Cfg\u{2019} must have field \u{2018}Version\u{2019}");
    assert_eq!(
        check_version(&json!({"version": 1}), "Cfg").unwrap_err().to_string(),
        "\u{2018}Version\u{2019} field in struct \u{2018}Cfg\u{2019} must be a string type"
    );
}
