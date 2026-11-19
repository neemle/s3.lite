use s3lite_kernel::domain::kernel::net::*;
use std::io::{Error as IoError, ErrorKind};

fn err(test_error: impl std::error::Error + Send + Sync + 'static) -> anyhow::Error {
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
    assert_eq!(parse_go_url("h:9000").unwrap().opaque, "9000", "scheme:opaque form");
    assert_eq!(parse_go_url("//host/p").unwrap().host, "host");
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
fn parse_go_url_is_the_raw_parser() {
    let go_url = parse_go_url("*").unwrap();
    assert_eq!(go_url.path, "*");
    assert_eq!(go_url.escaped_path(), "*");
    let go_url = parse_go_url("mailto:me@example.com").unwrap();
    assert_eq!((go_url.scheme.as_str(), go_url.opaque.as_str()), ("mailto", "me@example.com"));
    assert_eq!(go_url.string(), "mailto:me@example.com");
    let go_url = parse_go_url("http://h/p?").unwrap();
    assert!(go_url.force_query);
    assert_eq!(go_url.request_uri(), "/p?");
    assert_eq!(go_url.string(), "http://h/p?");
    let go_url = parse_go_url("HTTP://H/p").unwrap();
    assert_eq!(go_url.scheme, "http", "schemes are lower-cased");
    let go_url = parse_go_url("file:/etc/hosts").unwrap();
    assert!(go_url.omit_host);
    assert_eq!(go_url.path, "/etc/hosts");
    assert_eq!(go_url.string(), "file:/etc/hosts");
    let go_url = parse_go_url("file:///etc/hosts").unwrap();
    assert!(!go_url.omit_host);
    assert_eq!(go_url.string(), "file:///etc/hosts");
    let error = parse_go_url("http://h/%zz").unwrap_err().to_string();
    assert!(error.starts_with("parse \"http://h/%zz\": "), "{error}");
    let error = parse_go_url("http://h/#%zz").unwrap_err().to_string();
    assert!(error.starts_with("parse \"http://h/#%zz\": "), "{error}");
}

#[test]
fn escaped_path_keeps_a_canonical_raw_path() {
    let go_url = parse_go_url("http://h/a%2Fb/c").unwrap();
    assert_eq!(go_url.path, "/a/b/c");
    assert_eq!(go_url.raw_path, "/a%2Fb/c");
    assert_eq!(go_url.escaped_path(), "/a%2Fb/c");
    let mut url = go_url;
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

#[test]
fn url_string_edge_cases() {
    let empty = URL::default();
    assert!(empty.is_blank());
    assert_eq!(empty.string(), "");
    let rel = URL { path: "a:b/c".into(), ..Default::default() };
    assert_eq!(rel.string(), "./a:b/c", "a colon in the first segment needs a ./ prefix");
    let nohost_path = URL { scheme: "x".into(), host: "h".into(), path: "p".into(), ..Default::default() };
    assert_eq!(nohost_path.string(), "x://h/p", "a relative path gets a slash after the host");
    let user_only = URL { scheme: "x".into(), user: Some(Userinfo { username: "u".into(), password: None }), host: "h".into(), ..Default::default() };
    assert_eq!(user_only.string(), "x://u@h");
    let frag = URL { path: "/p".into(), fragment: "a b".into(), ..Default::default() };
    assert_eq!(frag.string(), "/p#a%20b");
    let frag_raw = URL { path: "/p".into(), fragment: "a/b".into(), raw_fragment: "a%2Fb".into(), ..Default::default() };
    assert_eq!(frag_raw.string(), "/p#a%2Fb");
    let omit = URL { scheme: "file".into(), path: "/etc".into(), omit_host: true, ..Default::default() };
    assert_eq!(omit.string(), "file:/etc");
    let host_esc = URL { scheme: "x".into(), host: "a b".into(), ..Default::default() };
    assert_eq!(host_esc.string(), "x://a%20b");
    let pw = Userinfo { username: "a b".into(), password: Some("c:d".into()) };
    assert_eq!(pw.string(), "a%20b:c%3Ad");
    assert_eq!(pw.username(), "a b");
}

#[test]
fn parse_query_semantics() {
    let query = parse_query("a=1&b&c=%20x&a=2&&d=%zz&e=1;f=2&g+h=i+j");
    assert_eq!(query["a"], vec!["1", "2"]);
    assert_eq!(query["b"], vec![""]);
    assert_eq!(query["c"], vec![" x"]);
    assert!(!query.contains_key("d"), "undecodable pairs are skipped");
    assert!(!query.contains_key("e") && !query.contains_key("f"), "semicolons are rejected like Go does");
    assert_eq!(query["g h"], vec!["i j"]);
    assert!(parse_query("").is_empty());
    let bad_key = parse_query("%zz=1&ok=2");
    assert_eq!(bad_key.len(), 1);
}

// ---- error classification ----

fn io(kind: ErrorKind) -> anyhow::Error {
    err(IoError::new(kind, "x"))
}

#[test]
fn conn_refused_detection() {
    assert!(is_conn_refused_err(&io(ErrorKind::ConnectionRefused)));
    assert!(is_conn_refused_err(&err(IoError::from_raw_os_error(111))));
    assert!(is_conn_refused_err(&anyhow::anyhow!("dial tcp: Connection Refused")));
    assert!(is_conn_refused_err(&anyhow::anyhow!("No connection could be made because the target machine actively refused it")));
    assert!(is_conn_refused_err(&io(ErrorKind::Other).context("wrapped").context("refused: connection refused")));
    assert!(!is_conn_refused_err(&io(ErrorKind::NotFound)));
    assert!(!is_conn_refused_err(&anyhow::anyhow!("something else")));
}

#[test]
fn conn_reset_detection() {
    assert!(is_conn_reset_err(&io(ErrorKind::ConnectionReset)));
    assert!(is_conn_reset_err(&err(IoError::from_raw_os_error(104))));
    assert!(is_conn_reset_err(&anyhow::anyhow!("read: connection reset by peer")));
    assert!(is_conn_reset_err(&anyhow::anyhow!("An existing connection was forcibly closed by the remote host")));
    assert!(!is_conn_reset_err(&io(ErrorKind::BrokenPipe)));
    assert!(!is_conn_reset_err(&anyhow::anyhow!("nope")));
}

#[test]
fn network_down_classification_by_io_kind() {
    for k in [
        ErrorKind::ConnectionRefused,
        ErrorKind::ConnectionReset,
        ErrorKind::ConnectionAborted,
        ErrorKind::NotConnected,
        ErrorKind::AddrNotAvailable,
        ErrorKind::BrokenPipe,
        ErrorKind::HostUnreachable,
        ErrorKind::NetworkUnreachable,
        ErrorKind::NetworkDown,
    ] {
        assert!(is_network_or_host_down(&io(k), false), "{k:?}");
        assert!(is_network_or_host_down(&io(k), true), "{k:?} counts as down even when timeouts are expected");
    }
    assert!(!is_network_or_host_down(&io(ErrorKind::NotFound), false));
    assert!(!is_network_or_host_down(&io(ErrorKind::PermissionDenied), true));
}

#[test]
fn timeouts_depend_on_expect_timeouts() {
    assert!(is_network_or_host_down(&io(ErrorKind::TimedOut), false));
    assert!(!is_network_or_host_down(&io(ErrorKind::TimedOut), true));
    // textual timeouts
    assert!(is_network_or_host_down(&anyhow::anyhow!("dial tcp: i/o timeout"), true), "an i/o timeout is a network failure either way");
    assert!(is_network_or_host_down(&anyhow::anyhow!("net/http: TLS handshake timeout"), true));
    assert!(is_network_or_host_down(&anyhow::anyhow!("operation timed out"), false));
    assert!(!is_network_or_host_down(&anyhow::anyhow!("operation timed out"), true));
    assert!(!is_network_or_host_down(&anyhow::anyhow!("context deadline exceeded"), true));
    assert!(is_network_or_host_down(&anyhow::anyhow!("context deadline exceeded"), false));
    // an Elapsed error from tokio::time::timeout
    let rt = tokio::runtime::Builder::new_current_thread().enable_time().start_paused(true).build().unwrap();
    let elapsed = || rt.block_on(async { tokio::time::timeout(std::time::Duration::from_millis(1), std::future::pending::<()>()).await.unwrap_err() });
    assert!(is_network_or_host_down(&err(elapsed()), false));
    assert!(!is_network_or_host_down(&err(elapsed()), true));
}

#[test]
fn cancellation_is_never_a_network_failure() {
    for message in ["context canceled", "operation canceled", "request canceled", "read: connection reset by peer: context canceled"] {
        assert!(!is_network_or_host_down(&anyhow::anyhow!(message), false), "{message}");
    }
}

#[test]
fn network_down_by_message() {
    for message in [
        "connection closed by foreign host",
        "write: broken pipe",
        "lookup foo: no such host",
        "network is unreachable",
        "host is unreachable",
        "no route to host",
        "dns error: failed",
        "failed to lookup address information",
        "Name or service not known",
        "Temporary failure in name resolution",
        "lookup x on 1.1.1.1:53: server misbehaving",
        "use of closed network connection",
        "connection refused",
        "connection reset by peer",
    ] {
        assert!(is_network_or_host_down(&anyhow::anyhow!(message), false), "{message}");
    }
    assert!(!is_network_or_host_down(&anyhow::anyhow!("permission denied"), false));
}

#[test]
fn canonical_raw_paths_may_contain_sub_delimiters_and_must_not_contain_unencoded_specials() {
    // sub-delims and ':' are legal in an encoded path
    let go_url = parse_go_url("http://h/a%2Fb:c;d=e,f!g(h)*'$&+@").unwrap();
    assert_eq!(go_url.path, "/a/b:c;d=e,f!g(h)*'$&+@");
    assert_eq!(go_url.raw_path, "/a%2Fb:c;d=e,f!g(h)*'$&+@");
    assert_eq!(go_url.escaped_path(), "/a%2Fb:c;d=e,f!g(h)*'$&+@");
    // brackets are accepted in a raw path as well (the path itself is escaped when it is printed)
    let mut url = go_url;
    url.path = "/x[1]/y".into();
    url.raw_path = "/x[1]/y".into();
    assert_eq!(url.escaped_path(), "/x[1]/y");
    // a raw path with a character that must be escaped is ignored
    url.raw_path = "/x y".into();
    url.path = "/x y".into();
    assert_eq!(url.escaped_path(), "/x%20y");
}

#[test]
fn bad_ports_after_a_bracketed_host_are_rejected() {
    let error = parse_go_url("http://[::1]x/").unwrap_err().to_string();
    assert!(error.contains("invalid port \"x\" after host"), "{error}");
    let error = parse_go_url("http://[::1]:8a/").unwrap_err().to_string();
    assert!(error.contains("invalid port \":8a\" after host"), "{error}");
    assert_eq!(parse_go_url("http://[::1]:80/").unwrap().host, "[::1]:80");
    // an IPv6 zone is unescaped piecewise
    assert_eq!(parse_go_url("http://[fe80::1%25en0]:80/").unwrap().host, "[fe80::1%en0]:80");
}

#[test]
fn raw_fragments_are_kept_when_the_escaping_is_not_canonical() {
    let go_url = parse_go_url("http://h/p#a%2Fb").unwrap();
    assert_eq!(go_url.fragment, "a/b");
    assert_eq!(go_url.raw_fragment, "a%2Fb");
    assert_eq!(go_url.string(), "http://h/p#a%2Fb");
    let plain = parse_go_url("http://h/p#abc").unwrap();
    assert_eq!(plain.raw_fragment, "");
}

#[test]
fn parent_references_are_cleaned_but_never_climb_above_a_relative_root() {
    assert_eq!(parse_url("../../x").unwrap().path, "../../x");
    assert_eq!(parse_url("a/../../x").unwrap().path, "../x");
    assert_eq!(parse_url("/../x").unwrap().path, "/x");
    assert_eq!(parse_url("http://h/a/b/../../../c").unwrap().path, "/c");
}

#[test]
fn urls_with_only_a_scheme_or_only_userinfo_print_without_an_authority_marker() {
    assert_eq!(URL { scheme: "x".into(), ..Default::default() }.string(), "x:");
    let user = URL { scheme: "x".into(), user: Some(Userinfo { username: "u".into(), password: None }), ..Default::default() };
    assert_eq!(user.string(), "x://u@");
}

#[test]
fn escape_errors_in_userinfo_and_ipv6_zones_are_reported() {
    for bad in ["http://%zz@h/", "http://u:%zz@h/", "http://[a%zz%25b]/", "http://[a%25%zz]/"] {
        let error = parse_go_url(bad).unwrap_err().to_string();
        assert!(error.contains("invalid URL escape"), "{bad}: {error}");
    }
}

#[test]
fn json_decoding_rejects_non_strings() {
    assert!(serde_json::from_str::<Host>("5").is_err());
    assert!(serde_json::from_str::<URL>("[]").is_err());
}

