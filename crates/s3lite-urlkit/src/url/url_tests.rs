//! Unit tests of the URL value: the RawPath hint it keeps, the authority it prints, the request target it hands
//! an HTTP request line, and how a reference resolves against it.

use super::URL;
use crate::url::Userinfo;

fn user(username: &str, password: Option<&str>) -> Option<Userinfo> {
    Some(Userinfo { username: username.to_string(), password: password.map(str::to_string) })
}

#[test]
fn a_path_keeps_a_raw_hint_only_when_the_written_text_is_not_canonical() {
    let mut url = URL::default();
    url.set_path("/a%2Fb").unwrap();
    assert_eq!((url.path.as_str(), url.raw_path.as_str()), ("/a/b", "/a%2Fb"));
    url.set_path("/a%20b").unwrap();
    assert_eq!((url.path.as_str(), url.raw_path.as_str()), ("/a b", ""));
    url.set_path("").unwrap();
    assert_eq!((url.path.as_str(), url.raw_path.as_str()), ("", ""));
    assert_eq!(url.set_path("/a%zz"), Err("invalid URL escape \"%zz\"".to_string()));
}

#[test]
fn a_fragment_is_decoded_into_its_field() {
    let mut url = URL::default();
    url.set_fragment("a%20b").unwrap();
    assert_eq!(url.fragment, "a b");
    url.set_fragment("").unwrap();
    assert_eq!(url.fragment, "");
    assert_eq!(url.set_fragment("%zz"), Err("invalid URL escape \"%zz\"".to_string()));
}

#[test]
fn the_hint_is_used_only_when_it_is_a_valid_encoding_of_the_path() {
    let printed = |path: &str, raw_path: &str| URL { path: path.to_string(), raw_path: raw_path.to_string(), ..URL::default() }.escaped_path();
    assert_eq!(printed("/a/b/c", "/a%2Fb/c"), "/a%2Fb/c");
    assert_eq!(printed("/x[1]/y", "/x[1]/y"), "/x[1]/y");
    assert_eq!(printed("/a/b/c", "/zzz"), "/a/b/c");
    assert_eq!(printed("/a b", "/a b"), "/a%20b");
    assert_eq!(printed("/a<b", "/a<b"), "/a%3Cb");
    assert_eq!(printed("/\u{e9}", "/\u{e9}"), "/%C3%A9");
    assert_eq!(printed("/a b", ""), "/a%20b");
    assert_eq!(printed("/a%zz", "/a%zz"), "/a%25zz");
    assert_eq!(printed("*", ""), "*");
    assert_eq!(printed("", ""), "");
}

#[test]
fn an_authority_is_printed_only_when_there_is_something_to_print() {
    assert_eq!(URL::default().authority(), "");
    let hidden = URL { scheme: "file".to_string(), omit_host: true, path: "/p".to_string(), ..URL::default() };
    assert_eq!(hidden.authority(), "");
    assert_eq!(URL { host: "h".to_string(), ..hidden.clone() }.authority(), "//h");
    assert_eq!(URL { user: user("u", None), ..hidden.clone() }.authority(), "//u@");
    assert_eq!(URL { scheme: "x".to_string(), user: user("u", None), ..URL::default() }.authority(), "//u@");
    assert_eq!(URL { scheme: "x".to_string(), ..URL::default() }.authority(), "");
    assert_eq!(URL { host: "a b".to_string(), ..URL::default() }.authority(), "//a%20b");
}

#[test]
fn string_reassembles_the_url_the_way_reference_prints_it() {
    let url = URL {
        scheme: "https".to_string(),
        user: user("user", Some("pw")),
        host: "example.com:9000".to_string(),
        path: "/a b/c".to_string(),
        raw_query: "x=1&y=2".to_string(),
        fragment: "frag".to_string(),
        ..URL::default()
    };
    assert_eq!(url.string(), "https://user:pw@example.com:9000/a%20b/c?x=1&y=2#frag");
    assert_eq!(URL::default().string(), "");
    assert_eq!(URL { scheme: "a".to_string(), opaque: "x".to_string(), ..URL::default() }.string(), "a:x");
    assert_eq!(URL { scheme: "a".to_string(), opaque: "//x".to_string(), ..URL::default() }.string(), "a://x");
    assert_eq!(URL { scheme: "http".to_string(), host: "h".to_string(), path: "x".to_string(), ..URL::default() }.string(), "http://h/x");
    assert_eq!(URL { scheme: "x".to_string(), path: "p".to_string(), ..URL::default() }.string(), "x://p");
    assert_eq!(URL { path: "a:b".to_string(), ..URL::default() }.string(), "./a:b");
    assert_eq!(URL { path: "a/b:c".to_string(), ..URL::default() }.string(), "a/b:c");
    assert_eq!(URL { force_query: true, ..URL::default() }.string(), "?");
    assert_eq!(URL { raw_query: "q".to_string(), ..URL::default() }.string(), "?q");
    assert_eq!(URL { fragment: "a b".to_string(), ..URL::default() }.string(), "#a%20b");
}

#[test]
fn a_reference_resolves_against_an_absolute_receiver() {
    let base = URL { scheme: "https".to_string(), host: "h".to_string(), path: "/a/b".to_string(), ..URL::default() };
    assert_eq!(base.parse_text("../c").unwrap().string(), "https://h/c");
    assert_eq!(base.parse_text("?x=1").unwrap().raw_query, "x=1");
    let relative = URL { path: "/x".to_string(), ..URL::default() };
    assert!(relative.parse_text("y").is_err());
    assert!(base.parse_text("http://[").is_err());
}

#[test]
fn the_query_is_parsed_from_the_encoded_text() {
    let url = URL { raw_query: "a=1&b=%zz&c=2".to_string(), ..URL::default() };
    let values = url.query();
    assert_eq!((values.get_value("a"), values.get_value("c")), ("1".to_string(), "2".to_string()));
    assert!(!values.contains_key("b"));
    assert!(URL::default().query().is_empty());
}

#[test]
fn request_uri_hands_the_request_line_its_target() {
    let plain = URL { scheme: "http".to_string(), host: "h".to_string(), ..URL::default() };
    assert_eq!(plain.request_uri(), "/");
    let with_path = URL { scheme: "http".to_string(), host: "h".to_string(), path: "/a b".to_string(), raw_query: "x=1".to_string(), ..URL::default() };
    assert_eq!(with_path.request_uri(), "/a%20b?x=1");
    let opaque = URL { scheme: "a".to_string(), opaque: "x".to_string(), raw_query: "q".to_string(), ..URL::default() };
    assert_eq!(opaque.request_uri(), "x?q");
    let slashes = URL { scheme: "a".to_string(), opaque: "//x".to_string(), ..URL::default() };
    assert_eq!(slashes.request_uri(), "a://x");
    assert_eq!(URL { force_query: true, ..URL::default() }.request_uri(), "/?");
    let hinted = URL { path: "/b/o/k".to_string(), raw_path: "/b/o%2Fk".to_string(), ..URL::default() };
    assert_eq!(hinted.request_uri(), "/b/o%2Fk");
}

#[test]
fn hostname_and_port_split_the_host_the_way_its_callers_read_it() {
    let url = URL { host: "example.com:9000".to_string(), ..URL::default() };
    assert_eq!((url.hostname(), url.port()), ("example.com".to_string(), "9000".to_string()));
    let url = URL { host: "[::1]:9000".to_string(), ..URL::default() };
    assert_eq!((url.hostname(), url.port()), ("::1".to_string(), "9000".to_string()));
    let url = URL { host: "example.com".to_string(), ..URL::default() };
    assert_eq!((url.hostname(), url.port()), ("example.com".to_string(), String::new()));
}

#[test]
fn a_url_is_a_plain_value_that_prints_itself() {
    let url = URL { scheme: "http".to_string(), host: "h".to_string(), path: "/p".to_string(), ..URL::default() };
    assert_eq!(format!("{url}"), url.string());
    assert_eq!(url.clone(), url);
    assert_ne!(url, URL::default());
    assert!(format!("{url:?}").contains("scheme"));
    assert_eq!(std::collections::HashSet::from([url.clone(), url]).len(), 1);
}
