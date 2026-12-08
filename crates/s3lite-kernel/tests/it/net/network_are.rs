use s3lite_kernel::domain::kernel::net::*;
use std::io::Error as IoError;
use std::io::ErrorKind;
use crate::net::parse_port::err;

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
    assert!(!query.contains_key("e") && !query.contains_key("f"), "semicolons are rejected like the reference does");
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
    let wire_url = parse_wire_url("http://h/a%2Fb:c;d=e,f!g(h)*'$&+@").unwrap();
    assert_eq!(wire_url.path, "/a/b:c;d=e,f!g(h)*'$&+@");
    assert_eq!(wire_url.raw_path, "/a%2Fb:c;d=e,f!g(h)*'$&+@");
    assert_eq!(wire_url.escaped_path(), "/a%2Fb:c;d=e,f!g(h)*'$&+@");
    // brackets are accepted in a raw path as well (the path itself is escaped when it is printed)
    let mut url = wire_url;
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
    let error = parse_wire_url("http://[::1]x/").unwrap_err().to_string();
    assert!(error.contains("invalid port \"x\" after host"), "{error}");
    let error = parse_wire_url("http://[::1]:8a/").unwrap_err().to_string();
    assert!(error.contains("invalid port \":8a\" after host"), "{error}");
    assert_eq!(parse_wire_url("http://[::1]:80/").unwrap().host, "[::1]:80");
    // an IPv6 zone is unescaped piecewise
    assert_eq!(parse_wire_url("http://[fe80::1%25en0]:80/").unwrap().host, "[fe80::1%en0]:80");
}

#[test]
fn raw_fragments_are_kept_when_the_escaping_is_not_canonical() {
    let wire_url = parse_wire_url("http://h/p#a%2Fb").unwrap();
    assert_eq!(wire_url.fragment, "a/b");
    assert_eq!(wire_url.raw_fragment, "a%2Fb");
    assert_eq!(wire_url.string(), "http://h/p#a%2Fb");
    let plain = parse_wire_url("http://h/p#abc").unwrap();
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
        let error = parse_wire_url(bad).unwrap_err().to_string();
        assert!(error.contains("invalid URL escape"), "{bad}: {error}");
    }
}

#[test]
fn json_decoding_rejects_non_strings() {
    assert!(serde_json::from_str::<Host>("5").is_err());
    assert!(serde_json::from_str::<URL>("[]").is_err());
}
