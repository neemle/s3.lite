use s3lite_kernel::domain::kernel::net::*;

pub(super) fn err(test_error: impl std::error::Error + Send + Sync + 'static) -> anyhow::Error {
    anyhow::Error::new(test_error)
}

// ---- Port ----

#[test]
fn parse_port_accepts_numbers_and_named_schemes() {
    assert_eq!(parse_port("0").unwrap(), Port(0));
    assert_eq!(parse_port("9000").unwrap(), Port(9000));
    assert_eq!(parse_port("65535").unwrap(), Port(65535));
    assert_eq!(parse_port("http").unwrap(), Port(80));
    assert_eq!(parse_port("https").unwrap(), Port(443));
}

#[test]
fn parse_port_rejects_bad_values() {
    assert_eq!(parse_port("65536").unwrap_err().to_string(), "port must be between 0 to 65535");
    assert_eq!(parse_port("-1").unwrap_err().to_string(), "port must be between 0 to 65535");
    for bad in ["", "abc", "80a", "ftp", "1.5"] {
        assert_eq!(parse_port(bad).unwrap_err().to_string(), "invalid port number", "{bad:?}");
    }
}

#[test]
fn port_conversions_and_display() {
    let port = Port::from(8080);
    assert_eq!(port.string(), "8080");
    assert_eq!(format!("{port}"), "8080");
    assert_eq!(u16::from(port), 8080);
    assert!(port == 8080u16);
    assert!(port != 1u16);
    assert!(Port(1) < Port(2));
}

// ---- host:port ----

#[test]
fn split_host_port_cases() {
    let ok = |input: &str| split_host_and_port(input).unwrap();
    assert_eq!(ok("host:80"), ("host".to_string(), "80".to_string()));
    assert_eq!(ok("host:"), ("host".to_string(), String::new()));
    assert_eq!(ok(":80"), (String::new(), "80".to_string()));
    assert_eq!(ok("[::1]:9000"), ("::1".to_string(), "9000".to_string()));
    assert_eq!(ok("[fe80::1%eth0]:1"), ("fe80::1%eth0".to_string(), "1".to_string()));
    let bad = |input: &str| split_host_and_port(input).unwrap_err().to_string();
    assert_eq!(bad("host"), "address host: missing port in address");
    assert_eq!(bad("a:b:c"), "address a:b:c: too many colons in address");
    assert_eq!(bad("[::1"), "address [::1: missing ']' in address");
    assert_eq!(bad("[::1]"), "address [::1]: missing port in address");
    assert_eq!(bad("[::1]x:80"), "address [::1]x:80: missing port in address");
    assert_eq!(bad("[::1]:80:90"), "address [::1]:80:90: too many colons in address");
    assert_eq!(bad("[::1]x:"), "address [::1]x:: missing port in address");
    assert_eq!(bad("ho[st:80"), "address ho[st:80: unexpected '[' in address");
    assert_eq!(bad("host]:80"), "address host]:80: unexpected ']' in address");
    assert_eq!(bad("[a]:80]"), "address [a]:80]: unexpected ']' in address");
}

#[test]
fn join_host_port_brackets_ipv6() {
    assert_eq!(join_host_and_port("host", "80"), "host:80");
    assert_eq!(join_host_and_port("::1", "80"), "[::1]:80");
    assert_eq!(join_host_and_port("", "80"), ":80");
}

// ---- Host ----

#[test]
fn parse_host_variants() {
    let host = parse_host("example.com").unwrap();
    assert_eq!((host.name.as_str(), host.port, host.is_port_set), ("example.com", Port(0), false));
    assert_eq!(host.string(), "example.com");
    let host = parse_host("example.com:9000").unwrap();
    assert_eq!((host.port, host.is_port_set), (Port(9000), true));
    assert_eq!(host.string(), "example.com:9000");
    assert_eq!(parse_host("[::1]:80").unwrap().string(), "[::1]:80");
    assert_eq!(parse_host("[::1]").unwrap().name, "::1");
    assert_eq!(parse_host("10.0.0.1").unwrap().name, "10.0.0.1");
    assert!(parse_host("fe80::1%eth0").is_err(), "bare ipv6 has too many colons");
    assert_eq!(parse_host("[fe80::1%eth0]:7").unwrap().name, "fe80::1%eth0");
    assert_eq!(parse_host("host.:80").unwrap().name, "host.", "a trailing dot is a valid FQDN");
    assert_eq!(parse_host(":80").unwrap().name, "");
    assert!(parse_host(":80").unwrap().is_blank());
    assert!(!host.is_blank());
}

#[test]
fn parse_host_errors() {
    let bad = |input: &str| parse_host(input).unwrap_err().to_string();
    assert_eq!(bad(""), "invalid argument");
    assert_eq!(bad("host:99999"), "port must be between 0 to 65535");
    assert_eq!(bad("host:xyz"), "invalid port number");
    assert_eq!(bad("bad_host.com"), "invalid hostname");
    assert_eq!(bad("-leading.com"), "invalid hostname");
    assert_eq!(bad("a..b"), "invalid hostname");
    assert_eq!(bad(&format!("{}.com", "a".repeat(64))), "invalid hostname");
    assert_eq!(bad(&format!("{}.com", ["a"; 130].join("."))), "invalid hostname", "over 253 bytes");
    assert_eq!(bad("::1]:80"), "address ::1]:80: too many colons in address");
    assert_eq!(bad("a:b:c"), "address a:b:c: too many colons in address");
    assert_eq!(bad("host]:80"), "address host]:80: unexpected ']' in address");
    assert_eq!(bad("x]:80"), "address x]:80: unexpected ']' in address");
}

#[test]
fn must_parse_host_panics_with_the_parse_error() {
    assert_eq!(s3lite_testkit::catch_panic(|| must_parse_host("bad_host")).unwrap_err(), "invalid hostname");
}

// ---- URL parsing and printing ----

#[test]
fn parse_url_fills_default_ports_and_cleans_the_path() {
    let url = parse_url("http://example.com/a/./b/../c").unwrap();
    assert_eq!(url.scheme, "http");
    assert_eq!(url.host, "example.com");
    assert_eq!(url.path, "/a/c");
    assert_eq!(url.hostname(), "example.com");
    assert_eq!(url.port(), "");
    assert!(url.is_abs());
    assert_eq!(parse_url("https://h:8443/x/").unwrap().path, "/x/", "trailing slash is kept");
    assert_eq!(parse_url("https://h:8443/x/").unwrap().port(), "8443");
    assert_eq!(parse_wire_url("h:9000").unwrap().opaque, "9000", "scheme:opaque form");
    assert_eq!(parse_wire_url("//host/p").unwrap().host, "host");
    // without a scheme there is no default port to fill in, and an empty port is invalid
    assert_eq!(parse_url("//host/p").unwrap_err().to_string(), "invalid port number");
    assert_eq!(parse_url("//host:9/p").unwrap().host, "host:9");
    assert_eq!(parse_url("/rel/path/../x").unwrap().path, "/rel/x");
    assert!(!parse_url("/rel").unwrap().is_abs());
}

#[test]
fn parse_url_userinfo_query_and_fragment() {
    let url = parse_url("https://user:p%40ss@example.com:8443/p?a=1&b=2&a=3#frag%20ment").unwrap();
    let user = url.user.clone().unwrap();
    assert_eq!(user.username(), "user");
    assert_eq!(user.password(), ("p@ss".to_string(), true));
    assert_eq!(url.fragment, "frag ment");
    assert_eq!(url.raw_query, "a=1&b=2&a=3");
    let query = url.query();
    assert_eq!(query["a"], vec!["1", "3"]);
    assert_eq!(query["b"], vec!["2"]);
    assert_eq!(url.string(), "https://user:p%40ss@example.com:8443/p?a=1&b=2&a=3#frag%20ment");
    // user without password
    let url = parse_url("http://alice@host/").unwrap();
    assert_eq!(url.user.clone().unwrap().password(), (String::new(), false));
    assert_eq!(url.user.unwrap().string(), "alice");
}

#[test]
fn string_drops_default_ports_only() {
    assert_eq!(parse_url("http://h:80/p").unwrap().string(), "http://h/p");
    assert_eq!(parse_url("https://h:443/p").unwrap().string(), "https://h/p");
    assert_eq!(parse_url("http://h:443/p").unwrap().string(), "http://h:443/p");
    assert_eq!(parse_url("https://h:80/p").unwrap().string(), "https://h:80/p");
    assert_eq!(parse_url("http://[::1]:81/p").unwrap().string(), "http://[::1]:81/p");
}

#[test]
fn parse_url_errors() {
    let bad = |input: &str| parse_url(input).unwrap_err().to_string();
    assert_eq!(bad("http://"), "scheme appears with empty host");
    assert_eq!(bad("http:///x"), "scheme appears with empty host");
    assert!(bad("http://bad_host/").contains("invalid hostname"));
    assert!(bad("http://h:99999/").contains("port must be between 0 to 65535"));
    assert!(bad("http://h/\u{1}").contains("invalid control character in URL"));
    assert!(bad("http://h/%zz").contains("invalid URL escape"));
    assert!(bad(":nothing").contains("missing protocol scheme"));
    assert!(bad("1:b").contains("first path segment in URL cannot contain colon"));
    assert!(bad("http://[::1/").contains("missing ']' in host"));
    assert!(bad("http://h:abc/").contains("invalid port"));
    assert!(bad("http://u ser@h/").contains("invalid userinfo"));
    assert!(bad("http://h/#%zz").contains("invalid URL escape"));
}

#[test]
fn parse_reference_url_is_the_raw_parser() {
    let wire_url = parse_wire_url("*").unwrap();
    assert_eq!(wire_url.path, "*");
    assert_eq!(wire_url.escaped_path(), "*");
    let wire_url = parse_wire_url("mailto:me@example.com").unwrap();
    assert_eq!((wire_url.scheme.as_str(), wire_url.opaque.as_str()), ("mailto", "me@example.com"));
    assert_eq!(wire_url.string(), "mailto:me@example.com");
    let wire_url = parse_wire_url("http://h/p?").unwrap();
    assert!(wire_url.force_query);
    assert_eq!(wire_url.request_uri(), "/p?");
    assert_eq!(wire_url.string(), "http://h/p?");
    let wire_url = parse_wire_url("HTTP://H/p").unwrap();
    assert_eq!(wire_url.scheme, "http", "schemes are lower-cased");
    let wire_url = parse_wire_url("file:/etc/hosts").unwrap();
    assert!(wire_url.omit_host);
    assert_eq!(wire_url.path, "/etc/hosts");
    assert_eq!(wire_url.string(), "file:/etc/hosts");
    let wire_url = parse_wire_url("file:///etc/hosts").unwrap();
    assert!(!wire_url.omit_host);
    assert_eq!(wire_url.string(), "file:///etc/hosts");
    let error = parse_wire_url("http://h/%zz").unwrap_err().to_string();
    assert!(error.starts_with("parse \"http://h/%zz\": "), "{error}");
    let error = parse_wire_url("http://h/#%zz").unwrap_err().to_string();
    assert!(error.starts_with("parse \"http://h/#%zz\": "), "{error}");
}

#[test]
fn escaped_path_keeps_a_canonical_raw_path() {
    let wire_url = parse_wire_url("http://h/a%2Fb/c").unwrap();
    assert_eq!(wire_url.path, "/a/b/c");
    assert_eq!(wire_url.raw_path, "/a%2Fb/c");
    assert_eq!(wire_url.escaped_path(), "/a%2Fb/c");
    let mut url = wire_url;
    url.raw_path = "/bogus".into();
    assert_eq!(url.escaped_path(), "/a/b/c", "a raw path that does not decode to Path is ignored");
    url.raw_path = String::new();
    url.path = "/sp ace/é".into();
    assert_eq!(url.escaped_path(), "/sp%20ace/%C3%A9");
    url.raw_path = "/sp%ZZace".into();
    assert_eq!(url.escaped_path(), "/sp%20ace/%C3%A9");
}

#[test]
fn request_uri_forms() {
    let mut url = URL::default();
    assert_eq!(url.request_uri(), "/");
    url.path = "/a b".into();
    url.raw_query = "x=1".into();
    assert_eq!(url.request_uri(), "/a%20b?x=1");
    let mut opaque_url = URL { scheme: "http".into(), opaque: "//h/p".into(), ..Default::default() };
    assert_eq!(opaque_url.request_uri(), "http://h/p");
    opaque_url.opaque = "plain".into();
    assert_eq!(opaque_url.request_uri(), "plain");
}
