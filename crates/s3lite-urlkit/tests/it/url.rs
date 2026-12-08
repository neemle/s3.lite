use s3lite_urlkit::{parse_request_uri, parse_text, Userinfo, URL};
use std::collections::HashSet;

fn parsed(raw: &str) -> URL {
    parse_text(raw).unwrap_or_else(|error| panic!("{raw}: {error}"))
}

fn parse_error(raw: &str) -> String {
    parse_text(raw).unwrap_err().to_string()
}

#[test]
fn an_absolute_url_round_trips_through_all_its_parts() {
    let url = parsed("https://user:pw@example.com:9000/a%20b/c?x=1&y=2#frag");
    assert_eq!((url.scheme.as_str(), url.host.as_str(), url.path.as_str()), ("https", "example.com:9000", "/a b/c"));
    assert_eq!((url.raw_path.as_str(), url.raw_query.as_str(), url.fragment.as_str()), ("", "x=1&y=2", "frag"));
    assert_eq!(url.user, Some(Userinfo { username: "user".to_string(), password: Some("pw".to_string()) }));
    assert_eq!((url.hostname(), url.port()), ("example.com".to_string(), "9000".to_string()));
    assert_eq!(url.query().get_value("y"), "2");
    assert_eq!(url.string(), "https://user:pw@example.com:9000/a%20b/c?x=1&y=2#frag");
    assert_eq!(format!("{url}"), url.string());
}

#[test]
fn the_scheme_is_lowercased_and_may_hold_plus_minus_and_dot() {
    let url = parsed("HTTP://H/");
    assert_eq!((url.scheme.as_str(), url.host.as_str()), ("http", "H"));
    let url = parsed("a+b-c.d:rest");
    assert_eq!((url.scheme.as_str(), url.opaque.as_str()), ("a+b-c.d", "rest"));
    assert_eq!(url.string(), "a+b-c.d:rest");
    for tail in ["0", "+", "-", "."] {
        assert_eq!(parsed(&format!("a{tail}:rest")).scheme, format!("a{tail}"));
    }
}

fn assert_relative_references_print_back() {
    assert_eq!(parsed("/mnt/disk1").path, "/mnt/disk1");
    assert_eq!(parsed("/mnt/disk1").string(), "/mnt/disk1");
    assert_eq!(parsed("").string(), "");
    assert_eq!(parsed("a/b:c").string(), "a/b:c");
    assert_eq!(parsed("./a:b").string(), "./a:b");
}

fn assert_text_without_a_scheme_is_refused() {
    assert_eq!(parse_error("1http://x/"), "parse \"1http://x/\": first path segment in URL cannot contain colon");
    for first in ["+", "-", "."] {
        let raw = format!("{first}x:y");
        assert_eq!(parse_error(&raw), format!("parse {raw:?}: first path segment in URL cannot contain colon"));
    }
    assert_eq!(parse_error("ht tp://x"), "parse \"ht tp://x\": first path segment in URL cannot contain colon");
    assert_eq!(parse_error("[::1]:9000"), "parse \"[::1]:9000\": first path segment in URL cannot contain colon");
    assert_eq!(parse_error(":foo"), "parse \":foo\": missing protocol scheme");
}

#[test]
fn text_that_does_not_start_with_a_scheme_is_a_relative_reference() {
    assert_relative_references_print_back();
    assert_text_without_a_scheme_is_refused();
}

#[test]
fn a_relative_path_with_a_colon_in_its_first_segment_prints_with_a_dot_slash() {
    let url = URL { path: "a:b".to_string(), ..URL::default() };
    assert_eq!(url.string(), "./a:b");
    let url = URL { path: "a/b:c".to_string(), ..URL::default() };
    assert_eq!(url.string(), "a/b:c");
}

#[test]
fn opaque_urls_keep_their_text_and_query() {
    let url = parsed("mailto:a@b?subject=1");
    assert_eq!((url.opaque.as_str(), url.raw_query.as_str(), url.path.as_str()), ("a@b", "subject=1", ""));
    assert_eq!(url.string(), "mailto:a@b?subject=1");
    assert_eq!(parsed("file:").string(), "file:");
}

#[test]
fn the_authority_follows_two_slashes() {
    assert_eq!(parsed("//host/path").string(), "//host/path");
    assert_eq!(parsed("//host/path").host, "host");
    let url = parsed("///x");
    assert_eq!((url.host.as_str(), url.path.as_str()), ("", "///x"));
    assert_eq!(url.string(), "///x");
    let url = parsed("file:///etc/passwd");
    assert_eq!((url.host.as_str(), url.path.as_str(), url.omit_host), ("", "/etc/passwd", false));
    assert_eq!(url.string(), "file:///etc/passwd");
    let url = parsed("file:/etc/passwd");
    assert_eq!((url.host.as_str(), url.path.as_str(), url.omit_host), ("", "/etc/passwd", true));
    assert_eq!(url.string(), "file:/etc/passwd");
    assert_eq!(parsed("http://h").string(), "http://h");
}

#[test]
fn a_relative_path_after_a_host_gets_a_slash() {
    let url = URL { scheme: "http".to_string(), host: "h".to_string(), path: "x".to_string(), ..URL::default() };
    assert_eq!(url.string(), "http://h/x");
    let url = URL { scheme: "x".to_string(), path: "p".to_string(), ..URL::default() };
    assert_eq!(url.string(), "x://p");
}

#[test]
fn the_query_is_split_off_at_the_first_question_mark() {
    assert_eq!(parsed("http://h?x").raw_query, "x");
    let url = parsed("http://h/p??");
    assert_eq!((url.path.as_str(), url.raw_query.as_str(), url.force_query), ("/p", "?", false));
    let url = parsed("http://h?");
    assert_eq!((url.raw_query.as_str(), url.force_query), ("", true));
    assert_eq!(url.string(), "http://h?");
    assert_eq!(url.request_uri(), "/?");
}

#[test]
fn control_characters_are_rejected() {
    // the input is quoted with Debug escapes, like the reference's %q
    assert_eq!(parse_error("http://h/\u{7f}"), "parse \"http://h/\\u{7f}\": net/url: invalid control character in URL");
    assert_eq!(parse_error("a\nb"), "parse \"a\\nb\": net/url: invalid control character in URL");
}

#[test]
fn hosts_are_validated_and_decoded() {
    assert_eq!(parsed("http://h:80/p").host, "h:80");
    assert_eq!(parsed("http://h:/p").port(), "");
    assert_eq!(parse_error("http://h:abc/"), "parse \"http://h:abc/\": invalid port \":abc\" after host");
    assert_eq!(parse_error("http://ex%41mple/"), "parse \"http://ex%41mple/\": invalid URL escape \"%41\"");
    assert_eq!(parse_error("http://a b/"), "parse \"http://a b/\": invalid URL escape \" \"");
    let url = parsed("http://h%C3%A9/");
    assert_eq!(url.host, "h\u{e9}");
    assert_eq!(url.string(), "http://h%C3%A9/");
    assert_eq!(parsed("http://h\u{e9}/").host, "h\u{e9}");
}

fn assert_ip_literal_hosts() {
    let url = parsed("http://[::1]:9000/x");
    assert_eq!((url.host.as_str(), url.hostname(), url.port()), ("[::1]:9000", "::1".to_string(), "9000".to_string()));
    assert_eq!(url.string(), "http://[::1]:9000/x");
    assert_eq!(parsed("http://[::1]/").host, "[::1]");
    let url = parsed("http://[fe80::1%25en0]:80/");
    assert_eq!(url.host, "[fe80::1%en0]:80");
    assert_eq!(url.string(), "http://[fe80::1%25en0]:80/");
    assert_eq!(parsed("http://[fe80::1%25a%20b%41]/").host, "[fe80::1%a bA]");
}

fn assert_ip_literal_errors() {
    assert_eq!(parse_error("http://[::1/x"), "parse \"http://[::1/x\": missing ']' in host");
    assert_eq!(parse_error("http://[::1]:abc/"), "parse \"http://[::1]:abc/\": invalid port \":abc\" after host");
    assert_eq!(parse_error("http://[fe80::1%25a%00]/"), "parse \"http://[fe80::1%25a%00]/\": invalid URL escape \"%00\"");
    assert_eq!(parse_error("http://[fe80::1%25a b]/"), "parse \"http://[fe80::1%25a b]/\": invalid URL escape \" \"");
    assert_eq!(parse_error("http://[a b%25z]/"), "parse \"http://[a b%25z]/\": invalid URL escape \" \"");
}

#[test]
fn ip_literals_keep_their_brackets_and_zones() {
    assert_ip_literal_hosts();
    assert_ip_literal_errors();
}

#[test]
fn host_and_port_are_split_at_the_last_valid_port() {
    let split = |host: &str| {
        let url = URL { host: host.to_string(), ..URL::default() };
        (url.hostname(), url.port())
    };
    assert_eq!(split("h:80"), ("h".to_string(), "80".to_string()));
    assert_eq!(split("h"), ("h".to_string(), String::new()));
    assert_eq!(split("h:x"), ("h:x".to_string(), String::new()));
    assert_eq!(split("[::1]"), ("::1".to_string(), String::new()));
    assert_eq!(split("[::1]:80"), ("::1".to_string(), "80".to_string()));
    assert_eq!(split("[a"), ("[a".to_string(), String::new()));
}

#[test]
fn userinfo_is_parsed_and_printed_escaped() {
    let url = parsed("http://u@h/");
    assert_eq!(url.user, Some(Userinfo { username: "u".to_string(), password: None }));
    assert_eq!(url.string(), "http://u@h/");
    let url = parsed("http://a%40b:c%3Ad@h/");
    assert_eq!(url.user, Some(Userinfo { username: "a@b".to_string(), password: Some("c:d".to_string()) }));
    assert_eq!(url.string(), "http://a%40b:c%3Ad@h/");
    assert_eq!(url.user.as_ref().unwrap().to_string(), "a%40b:c%3Ad");
    assert_eq!(parsed("http://x@y@h/").user.unwrap().username, "x@y");
    assert_eq!(Userinfo::default().to_string(), "");
}

#[test]
fn bad_userinfo_is_rejected() {
    assert_eq!(parse_error("http://us er@h/"), "parse \"http://us er@h/\": net/url: invalid userinfo");
    assert_eq!(parse_error("http://u%zz@h/"), "parse \"http://u%zz@h/\": invalid URL escape \"%zz\"");
    assert_eq!(parse_error("http://a%zz:p@h/"), "parse \"http://a%zz:p@h/\": invalid URL escape \"%zz\"");
    assert_eq!(parse_error("http://a:p%zz@h/"), "parse \"http://a:p%zz@h/\": invalid URL escape \"%zz\"");
    assert_eq!(parse_error("http://u@h:x/"), "parse \"http://u@h:x/\": invalid port \":x\" after host");
}

#[test]
fn a_decoded_path_keeps_a_raw_hint_when_the_escaping_is_not_canonical() {
    let url = parsed("/a%2Fb/c");
    assert_eq!((url.path.as_str(), url.raw_path.as_str()), ("/a/b/c", "/a%2Fb/c"));
    assert_eq!(url.string(), "/a%2Fb/c");
    let url = parsed("/a%20b");
    assert_eq!((url.path.as_str(), url.raw_path.as_str()), ("/a b", ""));
    assert_eq!(parse_error("/a%zz"), "parse \"/a%zz\": invalid URL escape \"%zz\"");
}

#[test]
fn the_raw_path_hint_is_used_only_when_it_is_a_valid_encoding_of_the_path() {
    let printed = |path: &str, raw_path: &str| URL { path: path.to_string(), raw_path: raw_path.to_string(), ..URL::default() }.string();
    assert_eq!(printed("/a/b/c", "/a%2Fb/c"), "/a%2Fb/c");
    assert_eq!(printed("/x[1]/y", "/x[1]/y"), "/x[1]/y");
    assert_eq!(printed("/a/b/c", "/zzz"), "/a/b/c");
    assert_eq!(printed("/a b", "/a b"), "/a%20b");
    assert_eq!(printed("/a<b", "/a<b"), "/a%3Cb");
    assert_eq!(printed("/\u{e9}", "/\u{e9}"), "/%C3%A9");
    assert_eq!(printed("/a b", ""), "/a%20b");
    assert_eq!(printed("*", ""), "*");
}

#[test]
fn a_fragment_is_decoded_and_printed_escaped() {
    let url = parsed("/p#a%20b");
    assert_eq!(url.fragment, "a b");
    assert_eq!(url.string(), "/p#a%20b");
    assert_eq!(parsed("/p#a/b").string(), "/p#a/b");
    assert_eq!(parsed("/p#").fragment, "");
    assert_eq!(parse_error("/p#%zz"), "parse \"/p#%zz\": invalid URL escape \"%zz\"");
}

fn assert_request_targets_parse() {
    let url = parse_request_uri("/b/o%2Fk?x").unwrap();
    assert_eq!((url.path.as_str(), url.raw_path.as_str()), ("/b/o/k", "/b/o%2Fk"));
    assert_eq!(url.request_uri(), "/b/o%2Fk?x");
    assert_eq!(parse_request_uri("*").unwrap().path, "*");
    assert_eq!(parse_request_uri("http://h/p").unwrap().host, "h");
    assert_eq!(parse_request_uri("mailto:x").unwrap().opaque, "x");
}

fn assert_request_targets_with_slashes_and_errors() {
    assert_eq!(parse_request_uri("//host/p").unwrap().path, "//host/p");
    assert_eq!(parse_request_uri("///x").unwrap().path, "///x");
    assert_eq!(parse_request_uri("").unwrap_err().to_string(), "parse \"\": empty url");
    assert_eq!(parse_request_uri("rel").unwrap_err().to_string(), "parse \"rel\": invalid URI for request");
    assert_eq!(parse_request_uri("/a%zz").unwrap_err().to_string(), "parse \"/a%zz\": invalid URL escape \"%zz\"");
}

#[test]
fn request_targets_follow_the_request_line_rules() {
    assert_request_targets_parse();
    assert_request_targets_with_slashes_and_errors();
}

#[test]
fn request_uri_is_path_query_or_opaque_query() {
    assert_eq!(parsed("http://h").request_uri(), "/");
    assert_eq!(parsed("http://h/a%20b?x=1").request_uri(), "/a%20b?x=1");
    let opaque = URL { scheme: "a".to_string(), opaque: "x".to_string(), raw_query: "q".to_string(), ..URL::default() };
    assert_eq!(opaque.request_uri(), "x?q");
    let slashes = URL { scheme: "a".to_string(), opaque: "//x".to_string(), ..URL::default() };
    assert_eq!(slashes.request_uri(), "a://x");
}

#[test]
fn a_reference_resolves_against_an_absolute_receiver() {
    assert_eq!(parsed("https://h/a/b").parse_text("../c").unwrap().string(), "https://h/c");
    assert!(parsed("/x").parse_text("y").is_err());
    assert!(parsed("https://h/").parse_text("http://[").is_err());
}

#[test]
fn urls_are_plain_values() {
    let url = parsed("http://h/p");
    assert_eq!(url.clone(), url);
    assert_ne!(url, URL::default());
    assert!(format!("{url:?}").contains("scheme"));
    assert_eq!(HashSet::from([url.clone(), url]).len(), 1);
    let user = Userinfo { username: "u".to_string(), password: None };
    assert_eq!(user.clone(), user);
    assert_eq!(HashSet::from([user.clone(), user.clone()]).len(), 1);
    assert!(format!("{user:?}").contains("username"));
}

#[test]
fn the_authority_of_a_hand_built_url_is_printed_unless_it_is_empty_and_omitted() {
    let user = Some(Userinfo { username: "u".to_string(), password: None });
    let hidden = URL { scheme: "file".to_string(), omit_host: true, path: "/p".to_string(), ..URL::default() };
    assert_eq!(hidden.string(), "file:/p");
    let with_host = URL { host: "h".to_string(), ..hidden.clone() };
    assert_eq!(with_host.string(), "file://h/p");
    let with_user = URL { user: user.clone(), path: String::new(), ..hidden };
    assert_eq!(with_user.string(), "file://u@");
    let only_user = URL { scheme: "x".to_string(), user, ..URL::default() };
    assert_eq!(only_user.string(), "x://u@");
}
