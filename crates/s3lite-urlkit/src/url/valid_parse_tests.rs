//! Unit tests of the Go `url.Parse` port: the scheme split, the authority (userinfo, host, IP-literal and zone),
//! the query split, the request-line rules and the errors each of them reports.

use super::{
    check_relative, get_scheme, parse, parse_authority, parse_host, parse_request_uri, parse_text, split_authority,
    split_host_port, split_query, valid_encoded, valid_optional_port, valid_userinfo,
};
use crate::escape::Mode;
use crate::url::Userinfo;
use crate::url::URL;

#[test]
fn the_scheme_runs_to_the_first_colon() {
    assert_eq!(get_scheme("HTTP://H/"), Ok(("HTTP", "//H/")));
    assert_eq!(get_scheme("a+b-c.d:rest"), Ok(("a+b-c.d", "rest")));
    for tail in ["0", "+", "-", "."] {
        assert_eq!(get_scheme(&format!("a{tail}:rest")), Ok((format!("a{tail}").as_str(), "rest")));
    }
    assert_eq!(get_scheme("rel"), Ok(("", "rel")));
    assert_eq!(get_scheme(""), Ok(("", "")));
    assert_eq!(get_scheme("ht tp://x"), Ok(("", "ht tp://x")));
}

#[test]
fn a_scheme_may_not_start_with_a_digit_or_a_mark() {
    assert_eq!(get_scheme("1http://x/"), Ok(("", "1http://x/")));
    for first in ["+", "-", "."] {
        assert_eq!(get_scheme(&format!("{first}x:y")), Ok(("", format!("{first}x:y").as_str())));
    }
}

#[test]
fn a_colon_at_the_start_is_a_missing_scheme() {
    assert_eq!(get_scheme(":foo"), Err("missing protocol scheme".to_string()));
}

#[test]
fn an_optional_port_is_a_colon_and_digits() {
    assert!(valid_optional_port(""));
    assert!(valid_optional_port(":9000"));
    assert!(valid_optional_port(":"));
    assert!(!valid_optional_port(":x"));
    assert!(!valid_optional_port("9000"));
    assert!(!valid_optional_port(":9p"));
}

#[test]
fn userinfo_holds_the_sub_delimiters_and_nothing_else() {
    assert!(valid_userinfo(""));
    assert!(valid_userinfo("AZaz09-._~!$&'()*+,;=%@:"));
    assert!(valid_userinfo("u%20ser"));
    assert!(!valid_userinfo("us er"));
    assert!(!valid_userinfo("a/b"));
}

#[test]
fn a_host_keeps_its_port_and_its_brackets() {
    assert_eq!(parse_host("example.com:9000"), Ok("example.com:9000".to_string()));
    assert_eq!(parse_host("h:"), Ok("h:".to_string()));
    assert_eq!(parse_host(""), Ok(String::new()));
    assert_eq!(parse_host("[::1]:9000"), Ok("[::1]:9000".to_string()));
    assert_eq!(parse_host("[::1]"), Ok("[::1]".to_string()));
}

#[test]
fn a_host_with_a_bad_port_or_a_bad_bracket_is_refused() {
    assert_eq!(parse_host("h:x"), Err("invalid port \":x\" after host".to_string()));
    assert_eq!(parse_host("[::1]x"), Err("invalid port \"x\" after host".to_string()));
    assert_eq!(parse_host("[::1"), Err("missing ']' in host".to_string()));
}

#[test]
fn a_host_escapes_only_non_ascii_bytes_and_the_zone_keeps_its_percent() {
    assert_eq!(parse_host("%C3%A9"), Ok("\u{e9}".to_string()));
    assert_eq!(parse_host("a%41"), Err("invalid URL escape \"%41\"".to_string()));
    assert_eq!(parse_host("[::1%zz]"), Err("invalid URL escape \"%zz\"".to_string()));
    assert_eq!(parse_host("[::1%25eth0]:80"), Ok("[::1%eth0]:80".to_string()));
    assert_eq!(parse_host("[fe80::1%25%zz]"), Err("invalid URL escape \"%zz\"".to_string()));
}

#[test]
fn each_half_of_a_zoned_ip_literal_is_checked_on_its_own() {
    // "%25" splits an IP-literal in two: the text before it unescapes as a host, the text after it as a zone.
    assert_eq!(parse_host("[::%zz%25eth0]"), Err("invalid URL escape \"%zz\"".to_string()));
    assert_eq!(parse_host("[fe80::1%25e%20th0]"), Ok("[fe80::1%e th0]".to_string()));
}

#[test]
fn an_authority_is_a_host_or_userinfo_and_a_host() {
    assert_eq!(parse_authority("h"), Ok((None, "h".to_string())));
    assert_eq!(parse_authority(""), Ok((None, String::new())));
    assert_eq!(parse_authority("u@h"), Ok((Some(Userinfo { username: "u".to_string(), password: None }), "h".to_string())));
    assert_eq!(
        parse_authority("u:p@h"),
        Ok((Some(Userinfo { username: "u".to_string(), password: Some("p".to_string()) }), "h".to_string()))
    );
    assert_eq!(
        parse_authority("u:p:q@h"),
        Ok((Some(Userinfo { username: "u".to_string(), password: Some("p:q".to_string()) }), "h".to_string()))
    );
    assert_eq!(parse_authority("@h"), Ok((Some(Userinfo { username: String::new(), password: None }), "h".to_string())));
    assert_eq!(parse_authority("u@a%20b"), Err("invalid URL escape \"%20\"".to_string()));
    assert_eq!(parse_authority("u@a%C3%A9"), Ok((Some(Userinfo { username: "u".to_string(), password: None }), "a\u{e9}".to_string())));
}

#[test]
fn a_bad_authority_names_what_is_wrong() {
    assert_eq!(parse_authority("us er@h"), Err("net/url: invalid userinfo".to_string()));
    assert_eq!(parse_authority("u%zz@h"), Err("invalid URL escape \"%zz\"".to_string()));
    assert_eq!(parse_authority("a:p%zz@h"), Err("invalid URL escape \"%zz\"".to_string()));
    assert_eq!(parse_authority("a%zz:p@h"), Err("invalid URL escape \"%zz\"".to_string())); // the username half
    assert_eq!(parse_authority("u@h:x"), Err("invalid port \":x\" after host".to_string()));
}

#[test]
fn an_authority_without_userinfo_is_still_a_host_that_must_unescape() {
    assert_eq!(parse_authority("a%zz"), Err("invalid URL escape \"%zz\"".to_string()));
    assert_eq!(parse_authority("[::1"), Err("missing ']' in host".to_string()));
}

#[test]
fn a_bad_authority_is_refused_before_the_path_of_the_url_is_read() {
    assert_eq!(parse("http://a%zz/p", false).unwrap_err(), "invalid URL escape \"%zz\"".to_string());
    assert_eq!(parse_text("http://a%zz/p").unwrap_err().to_string(), "parse \"http://a%zz/p\": invalid URL escape \"%zz\"");
    assert_eq!(
        parse_request_uri("http://u%zz:p@h/p").unwrap_err().to_string(),
        "parse \"http://u%zz:p@h/p\": invalid URL escape \"%zz\""
    );
}

#[test]
fn valid_encoded_asks_the_component_set_except_for_the_punctuation_it_lists() {
    assert!(valid_encoded("!$&'()*+,;=:@[]%", Mode::Path));
    assert!(valid_encoded("a/b", Mode::Path));
    assert!(valid_encoded("%2F", Mode::Path));
    assert!(!valid_encoded("a b", Mode::Path));
    assert!(valid_encoded("*", Mode::Path));
    assert!(valid_encoded("*", Mode::Fragment));
    assert!(!valid_encoded("\u{e9}", Mode::Path));
}

#[test]
fn split_host_port_takes_only_a_port_that_is_digits() {
    assert_eq!(split_host_port("example.com:9000"), ("example.com".to_string(), "9000".to_string()));
    assert_eq!(split_host_port("example.com"), ("example.com".to_string(), String::new()));
    assert_eq!(split_host_port("example.com:x"), ("example.com:x".to_string(), String::new()));
    assert_eq!(split_host_port("h:"), ("h".to_string(), String::new()));
    assert_eq!(split_host_port("[::1]:9000"), ("::1".to_string(), "9000".to_string()));
    assert_eq!(split_host_port("[::1]"), ("::1".to_string(), String::new()));
    assert_eq!(split_host_port("[::1"), ("[:".to_string(), "1".to_string()));
}

#[test]
fn a_lone_trailing_question_mark_forces_an_empty_query() {
    let mut url = URL::default();
    assert_eq!(split_query(&mut url, "h?"), "h");
    assert!(url.force_query);
    let mut url = URL::default();
    assert_eq!(split_query(&mut url, "a?b?c"), "a");
    assert_eq!((url.raw_query.as_str(), url.force_query), ("b?c", false));
    let mut url = URL::default();
    assert_eq!(split_query(&mut url, "?x"), "");
    assert_eq!(url.raw_query, "x");
    let mut url = URL::default();
    assert_eq!(split_query(&mut url, "abc"), "abc");
    assert!(url.raw_query.is_empty());
}

#[test]
fn a_relative_reference_may_not_start_with_a_colon_bearing_segment() {
    assert_eq!(check_relative("rel", true), Err("invalid URI for request".to_string()));
    assert_eq!(check_relative("a:b", false), Err("first path segment in URL cannot contain colon".to_string()));
    assert_eq!(check_relative("[::1]:9000", false), Err("first path segment in URL cannot contain colon".to_string()));
    assert!(check_relative("a/b:c", false).is_ok());
    assert!(check_relative("/p", false).is_ok());
}

#[test]
fn two_slashes_start_an_authority_only_when_a_net_path_is_allowed() {
    let mut url = URL::default();
    assert_eq!(split_authority(&mut url, "//host/path", false), Ok("/path"));
    assert_eq!((url.host.as_str(), url.omit_host), ("host", false));
    let mut url = URL::default();
    assert_eq!(split_authority(&mut url, "///x", false), Ok("///x"));
    assert!(!url.omit_host);
    let mut url = URL::default();
    assert_eq!(split_authority(&mut url, "//host/p", true), Ok("//host/p"));
    assert!(url.host.is_empty());
    let mut url = URL { scheme: "file".to_string(), ..URL::default() };
    assert_eq!(split_authority(&mut url, "/etc/passwd", false), Ok("/etc/passwd"));
    assert!(url.omit_host);
    let mut url = URL { scheme: "file".to_string(), ..URL::default() };
    assert_eq!(split_authority(&mut url, "///etc/passwd", false), Ok("/etc/passwd"));
    assert!(!url.omit_host);
    let mut url = URL::default();
    assert_eq!(split_authority(&mut url, "rel", false), Ok("rel"));
}

#[test]
fn an_absolute_url_is_split_into_its_parts() {
    let url = parse_text("https://user:pw@example.com:9000/a%20b/c?x=1&y=2#frag").unwrap();
    assert_eq!((url.scheme.as_str(), url.host.as_str(), url.path.as_str()), ("https", "example.com:9000", "/a b/c"));
    assert_eq!((url.raw_path.as_str(), url.raw_query.as_str(), url.fragment.as_str()), ("", "x=1&y=2", "frag"));
    assert_eq!(url.user, Some(Userinfo { username: "user".to_string(), password: Some("pw".to_string()) }));
    assert_eq!((url.hostname(), url.port()), ("example.com".to_string(), "9000".to_string()));
}

#[test]
fn the_scheme_is_lower_cased_and_a_rootless_path_is_opaque() {
    let url = parse_text("HTTP://H/").unwrap();
    assert_eq!((url.scheme.as_str(), url.host.as_str()), ("http", "H"));
    let url = parse_text("a+b-c.d:rest").unwrap();
    assert_eq!((url.scheme.as_str(), url.opaque.as_str()), ("a+b-c.d", "rest"));
    let url = parse_text("mailto:a@b?subject=1").unwrap();
    assert_eq!((url.opaque.as_str(), url.raw_query.as_str(), url.path.as_str()), ("a@b", "subject=1", ""));
    let url = parse_text("file:").unwrap();
    assert_eq!((url.scheme.as_str(), url.opaque.as_str()), ("file", ""));
}

#[test]
fn a_star_and_the_empty_text_are_their_own_references() {
    let url = parse_text("*").unwrap();
    assert_eq!((url.path.as_str(), url.scheme.as_str()), ("*", ""));
    assert_eq!(parse_text("").unwrap(), URL::default());
    assert_eq!(parse("*", false).unwrap().path, "*");
}

#[test]
fn a_control_character_never_parses() {
    assert_eq!(parse_text("http://h/\u{7f}").unwrap_err().to_string(), "parse \"http://h/\\u{7f}\": net/url: invalid control character in URL");
    assert_eq!(parse_text("ht\tp://h").unwrap_err().to_string(), "parse \"ht\\tp://h\": net/url: invalid control character in URL");
    assert_eq!(parse_text("a\nb").unwrap_err().to_string(), "parse \"a\\nb\": net/url: invalid control character in URL");
}

#[test]
fn text_without_a_scheme_that_cannot_be_a_relative_reference_is_refused() {
    assert_eq!(parse_text("1http://x/").unwrap_err().to_string(), "parse \"1http://x/\": first path segment in URL cannot contain colon");
    assert_eq!(parse_text("ht tp://x").unwrap_err().to_string(), "parse \"ht tp://x\": first path segment in URL cannot contain colon");
    assert_eq!(parse_text(":foo").unwrap_err().to_string(), "parse \":foo\": missing protocol scheme");
}

#[test]
fn the_query_is_split_at_the_first_question_mark() {
    assert_eq!(parse_text("http://h?x").unwrap().raw_query, "x");
    let url = parse_text("http://h/p??").unwrap();
    assert_eq!((url.path.as_str(), url.raw_query.as_str(), url.force_query), ("/p", "?", false));
    let url = parse_text("http://h?").unwrap();
    assert_eq!((url.raw_query.as_str(), url.force_query), ("", true));
    assert_eq!(url.string(), "http://h?");
}

#[test]
fn a_path_and_a_fragment_are_unescaped_and_kept_separate() {
    let url = parse_text("/a%2Fb/c").unwrap();
    assert_eq!((url.path.as_str(), url.raw_path.as_str()), ("/a/b/c", "/a%2Fb/c"));
    let url = parse_text("/a%20b").unwrap();
    assert_eq!((url.path.as_str(), url.raw_path.as_str()), ("/a b", ""));
    let url = parse_text("/p#a%20b").unwrap();
    assert_eq!(url.fragment, "a b");
    assert_eq!(parse_text("/p#").unwrap().fragment, "");
    assert_eq!(parse_text("/p#a/b").unwrap().fragment, "a/b");
    assert_eq!(parse_text("/a%zz").unwrap_err().to_string(), "parse \"/a%zz\": invalid URL escape \"%zz\"");
    assert_eq!(parse_text("/p#%zz").unwrap_err().to_string(), "parse \"/p#%zz\": invalid URL escape \"%zz\"");
}

#[test]
fn a_request_target_follows_the_request_line_rules() {
    let url = parse_request_uri("/b/o%2Fk?x").unwrap();
    assert_eq!((url.path.as_str(), url.raw_path.as_str()), ("/b/o/k", "/b/o%2Fk"));
    assert_eq!(url.request_uri(), "/b/o%2Fk?x");
    assert_eq!(parse_request_uri("*").unwrap().path, "*");
    assert_eq!(parse_request_uri("http://h/p").unwrap().host, "h");
    assert_eq!(parse_request_uri("mailto:x").unwrap().opaque, "x");
    assert_eq!(parse_request_uri("//host/p").unwrap().path, "//host/p");
    assert_eq!(parse_request_uri("///x").unwrap().path, "///x");
    assert_eq!(parse_request_uri("").unwrap_err().to_string(), "parse \"\": empty url");
    assert_eq!(parse_request_uri("rel").unwrap_err().to_string(), "parse \"rel\": invalid URI for request");
    assert_eq!(parse_request_uri("/a%zz").unwrap_err().to_string(), "parse \"/a%zz\": invalid URL escape \"%zz\"");
}

#[test]
fn the_authority_of_a_request_target_is_not_parsed_from_two_slashes() {
    assert_eq!(parse("//host/p", true).unwrap().path, "//host/p");
    assert_eq!(parse("rel", true).unwrap_err(), "invalid URI for request".to_string());
    assert_eq!(parse("", true).unwrap_err(), "empty url".to_string());
    assert_eq!(parse("http://h/p", true).unwrap().host, "h");
}
