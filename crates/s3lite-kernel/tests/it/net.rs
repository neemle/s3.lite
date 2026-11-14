use s3lite_kernel::domain::kernel::net::*;
use std::io::{Error as IoError, ErrorKind};

fn err(e: impl std::error::Error + Send + Sync + 'static) -> anyhow::Error {
    anyhow::Error::new(e)
}

// ---- Port ----

#[test]
fn parse_port_accepts_numbers_and_named_schemes() {
    assert_eq!(ParsePort("0").unwrap(), Port(0));
    assert_eq!(ParsePort("9000").unwrap(), Port(9000));
    assert_eq!(ParsePort("65535").unwrap(), Port(65535));
    assert_eq!(ParsePort("http").unwrap(), Port(80));
    assert_eq!(ParsePort("https").unwrap(), Port(443));
}

#[test]
fn parse_port_rejects_bad_values() {
    assert_eq!(ParsePort("65536").unwrap_err().to_string(), "port must be between 0 to 65535");
    assert_eq!(ParsePort("-1").unwrap_err().to_string(), "port must be between 0 to 65535");
    for bad in ["", "abc", "80a", "ftp", "1.5"] {
        assert_eq!(ParsePort(bad).unwrap_err().to_string(), "invalid port number", "{bad:?}");
    }
}

#[test]
fn port_conversions_and_display() {
    let p = Port::from(8080);
    assert_eq!(p.String(), "8080");
    assert_eq!(format!("{p}"), "8080");
    assert_eq!(u16::from(p), 8080);
    assert!(p == 8080u16);
    assert!(p != 1u16);
    assert!(Port(1) < Port(2));
}

#[test]
fn free_ports_are_bindable_and_usually_differ() {
    let p = GetFreePort().unwrap();
    assert!(p.0 > 0);
    let l = std::net::TcpListener::bind(("127.0.0.1", p.0)).expect("the reported port is free");
    drop(l);
    let q = MustGetFreePort();
    assert!(q.0 > 0);
}

// ---- host:port ----

#[test]
fn split_host_port_cases() {
    let ok = |s: &str| SplitHostPort(s).unwrap();
    assert_eq!(ok("host:80"), ("host".to_string(), "80".to_string()));
    assert_eq!(ok("host:"), ("host".to_string(), String::new()));
    assert_eq!(ok(":80"), (String::new(), "80".to_string()));
    assert_eq!(ok("[::1]:9000"), ("::1".to_string(), "9000".to_string()));
    assert_eq!(ok("[fe80::1%eth0]:1"), ("fe80::1%eth0".to_string(), "1".to_string()));
    let bad = |s: &str| SplitHostPort(s).unwrap_err().to_string();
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
    assert_eq!(JoinHostPort("host", "80"), "host:80");
    assert_eq!(JoinHostPort("::1", "80"), "[::1]:80");
    assert_eq!(JoinHostPort("", "80"), ":80");
}

// ---- Host ----

#[test]
fn parse_host_variants() {
    let h = ParseHost("example.com").unwrap();
    assert_eq!((h.Name.as_str(), h.Port, h.IsPortSet), ("example.com", Port(0), false));
    assert_eq!(h.String(), "example.com");
    let h = ParseHost("example.com:9000").unwrap();
    assert_eq!((h.Port, h.IsPortSet), (Port(9000), true));
    assert_eq!(h.String(), "example.com:9000");
    assert_eq!(ParseHost("[::1]:80").unwrap().String(), "[::1]:80");
    assert_eq!(ParseHost("[::1]").unwrap().Name, "::1");
    assert_eq!(ParseHost("10.0.0.1").unwrap().Name, "10.0.0.1");
    assert!(ParseHost("fe80::1%eth0").is_err(), "bare ipv6 has too many colons");
    assert_eq!(ParseHost("[fe80::1%eth0]:7").unwrap().Name, "fe80::1%eth0");
    assert_eq!(ParseHost("host.:80").unwrap().Name, "host.", "a trailing dot is a valid FQDN");
    assert_eq!(ParseHost(":80").unwrap().Name, "");
    assert!(ParseHost(":80").unwrap().IsEmpty());
    assert!(!h.IsEmpty());
}

#[test]
fn parse_host_errors() {
    let bad = |s: &str| ParseHost(s).unwrap_err().to_string();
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
fn host_equality_and_constructors() {
    let a = NewHost("h", Port(1));
    assert!(a.IsPortSet);
    assert!(a.Equal(&ParseHost("h:1").unwrap()));
    assert!(!a.Equal(&ParseHost("h").unwrap()));
    assert_eq!(MustParseHost("h:1"), a);
    assert_eq!(format!("{a}"), "h:1");
    let hosts = StringsToHosts(&["a:1".to_string(), "b".to_string()]).unwrap();
    assert_eq!(hosts.iter().map(Host::String).collect::<Vec<_>>(), vec!["a:1", "b"]);
    assert!(StringsToHosts(&["ok".to_string(), "".to_string()]).is_err());
    assert!(StringsToHosts(&[]).unwrap().is_empty());
}

#[test]
fn must_parse_host_panics_with_the_parse_error() {
    assert_eq!(s3lite_testkit::catch_panic(|| MustParseHost("bad_host")).unwrap_err(), "invalid hostname");
}

#[test]
fn host_json_roundtrip() {
    let h = MustParseHost("example.com:443");
    assert_eq!(h.MarshalJSON().unwrap(), b"\"example.com:443\"");
    assert_eq!(serde_json::to_string(&h).unwrap(), "\"example.com:443\"");
    let mut back = Host::default();
    back.UnmarshalJSON(b"\"example.com:443\"").unwrap();
    assert_eq!(back, h);
    back.UnmarshalJSON(b"\"\"").unwrap();
    assert_eq!(back, Host::default());
    assert!(back.UnmarshalJSON(b"\"bad_host\"").is_err());
    assert!(back.UnmarshalJSON(b"5").is_err());
    assert_eq!(serde_json::from_str::<Host>("\"a:2\"").unwrap(), NewHost("a", Port(2)));
    assert_eq!(serde_json::from_str::<Host>("\"\"").unwrap(), Host::default());
    assert!(serde_json::from_str::<Host>("\"bad_host\"").is_err());
}

// ---- URL parsing and printing ----

#[test]
fn parse_url_fills_default_ports_and_cleans_the_path() {
    let u = ParseURL("http://example.com/a/./b/../c").unwrap();
    assert_eq!(u.Scheme, "http");
    assert_eq!(u.Host, "example.com");
    assert_eq!(u.Path, "/a/c");
    assert_eq!(u.Hostname(), "example.com");
    assert_eq!(u.Port(), "");
    assert!(u.IsAbs());
    assert_eq!(ParseURL("https://h:8443/x/").unwrap().Path, "/x/", "trailing slash is kept");
    assert_eq!(ParseURL("https://h:8443/x/").unwrap().Port(), "8443");
    assert_eq!(ParseGoURL("h:9000").unwrap().Opaque, "9000", "scheme:opaque form");
    assert_eq!(ParseGoURL("//host/p").unwrap().Host, "host");
    // without a scheme there is no default port to fill in, and an empty port is invalid
    assert_eq!(ParseURL("//host/p").unwrap_err().to_string(), "invalid port number");
    assert_eq!(ParseURL("//host:9/p").unwrap().Host, "host:9");
    assert_eq!(ParseURL("/rel/path/../x").unwrap().Path, "/rel/x");
    assert!(!ParseURL("/rel").unwrap().IsAbs());
}

#[test]
fn parse_url_userinfo_query_and_fragment() {
    let u = ParseURL("https://user:p%40ss@example.com:8443/p?a=1&b=2&a=3#frag%20ment").unwrap();
    let user = u.User.clone().unwrap();
    assert_eq!(user.Username(), "user");
    assert_eq!(user.Password(), ("p@ss".to_string(), true));
    assert_eq!(u.Fragment, "frag ment");
    assert_eq!(u.RawQuery, "a=1&b=2&a=3");
    let q = u.Query();
    assert_eq!(q["a"], vec!["1", "3"]);
    assert_eq!(q["b"], vec!["2"]);
    assert_eq!(u.String(), "https://user:p%40ss@example.com:8443/p?a=1&b=2&a=3#frag%20ment");
    // user without password
    let u = ParseURL("http://alice@host/").unwrap();
    assert_eq!(u.User.clone().unwrap().Password(), (String::new(), false));
    assert_eq!(u.User.unwrap().String(), "alice");
}

#[test]
fn string_drops_default_ports_only() {
    assert_eq!(ParseURL("http://h:80/p").unwrap().String(), "http://h/p");
    assert_eq!(ParseURL("https://h:443/p").unwrap().String(), "https://h/p");
    assert_eq!(ParseURL("http://h:443/p").unwrap().String(), "http://h:443/p");
    assert_eq!(ParseURL("https://h:80/p").unwrap().String(), "https://h:80/p");
    assert_eq!(ParseURL("http://[::1]:81/p").unwrap().String(), "http://[::1]:81/p");
}

#[test]
fn parse_url_errors() {
    let bad = |s: &str| ParseURL(s).unwrap_err().to_string();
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
fn parse_http_url_requires_http_or_https() {
    assert_eq!(ParseHTTPURL("http://h").unwrap().Scheme, "http");
    assert_eq!(ParseHTTPURL("https://h").unwrap().Scheme, "https");
    assert_eq!(ParseHTTPURL("ftp://h:21").unwrap_err().to_string(), "unexpected scheme found ftp");
    assert_eq!(ParseHTTPURL("ftp://h").unwrap_err().to_string(), "invalid port number", "no default port for other schemes");
    assert_eq!(ParseHTTPURL("/just/a/path").unwrap_err().to_string(), "unexpected scheme found ");
    assert_eq!(MustParseHTTPURL("http://h:81").Host, "h:81");
    assert_eq!(s3lite_testkit::catch_panic(|| MustParseHTTPURL("ftp://h:21")).unwrap_err(), "unexpected scheme found ftp");
}

#[test]
fn parse_go_url_is_the_raw_parser() {
    let u = ParseGoURL("*").unwrap();
    assert_eq!(u.Path, "*");
    assert_eq!(u.EscapedPath(), "*");
    let u = ParseGoURL("mailto:me@example.com").unwrap();
    assert_eq!((u.Scheme.as_str(), u.Opaque.as_str()), ("mailto", "me@example.com"));
    assert_eq!(u.String(), "mailto:me@example.com");
    let u = ParseGoURL("http://h/p?").unwrap();
    assert!(u.ForceQuery);
    assert_eq!(u.RequestURI(), "/p?");
    assert_eq!(u.String(), "http://h/p?");
    let u = ParseGoURL("HTTP://H/p").unwrap();
    assert_eq!(u.Scheme, "http", "schemes are lower-cased");
    let u = ParseGoURL("file:/etc/hosts").unwrap();
    assert!(u.OmitHost);
    assert_eq!(u.Path, "/etc/hosts");
    assert_eq!(u.String(), "file:/etc/hosts");
    let u = ParseGoURL("file:///etc/hosts").unwrap();
    assert!(!u.OmitHost);
    assert_eq!(u.String(), "file:///etc/hosts");
    let err = ParseGoURL("http://h/%zz").unwrap_err().to_string();
    assert!(err.starts_with("parse \"http://h/%zz\": "), "{err}");
    let err = ParseGoURL("http://h/#%zz").unwrap_err().to_string();
    assert!(err.starts_with("parse \"http://h/#%zz\": "), "{err}");
}

#[test]
fn escaped_path_keeps_a_canonical_raw_path() {
    let u = ParseGoURL("http://h/a%2Fb/c").unwrap();
    assert_eq!(u.Path, "/a/b/c");
    assert_eq!(u.RawPath, "/a%2Fb/c");
    assert_eq!(u.EscapedPath(), "/a%2Fb/c");
    let mut v = u.clone();
    v.RawPath = "/bogus".into();
    assert_eq!(v.EscapedPath(), "/a/b/c", "a raw path that does not decode to Path is ignored");
    v.RawPath = String::new();
    v.Path = "/sp ace/é".into();
    assert_eq!(v.EscapedPath(), "/sp%20ace/%C3%A9");
    v.RawPath = "/sp%ZZace".into();
    assert_eq!(v.EscapedPath(), "/sp%20ace/%C3%A9");
}

#[test]
fn request_uri_forms() {
    let mut u = URL::default();
    assert_eq!(u.RequestURI(), "/");
    u.Path = "/a b".into();
    u.RawQuery = "x=1".into();
    assert_eq!(u.RequestURI(), "/a%20b?x=1");
    let mut o = URL { Scheme: "http".into(), Opaque: "//h/p".into(), ..Default::default() };
    assert_eq!(o.RequestURI(), "http://h/p");
    o.Opaque = "plain".into();
    assert_eq!(o.RequestURI(), "plain");
}

#[test]
fn url_string_edge_cases() {
    let empty = URL::default();
    assert!(empty.IsEmpty());
    assert_eq!(empty.String(), "");
    let rel = URL { Path: "a:b/c".into(), ..Default::default() };
    assert_eq!(rel.String(), "./a:b/c", "a colon in the first segment needs a ./ prefix");
    let nohost_path = URL { Scheme: "x".into(), Host: "h".into(), Path: "p".into(), ..Default::default() };
    assert_eq!(nohost_path.String(), "x://h/p", "a relative path gets a slash after the host");
    let user_only = URL { Scheme: "x".into(), User: Some(Userinfo { username: "u".into(), password: None }), Host: "h".into(), ..Default::default() };
    assert_eq!(user_only.String(), "x://u@h");
    let frag = URL { Path: "/p".into(), Fragment: "a b".into(), ..Default::default() };
    assert_eq!(frag.String(), "/p#a%20b");
    let frag_raw = URL { Path: "/p".into(), Fragment: "a/b".into(), RawFragment: "a%2Fb".into(), ..Default::default() };
    assert_eq!(frag_raw.String(), "/p#a%2Fb");
    let omit = URL { Scheme: "file".into(), Path: "/etc".into(), OmitHost: true, ..Default::default() };
    assert_eq!(omit.String(), "file:/etc");
    let host_esc = URL { Scheme: "x".into(), Host: "a b".into(), ..Default::default() };
    assert_eq!(host_esc.String(), "x://a%20b");
    let pw = Userinfo { username: "a b".into(), password: Some("c:d".into()) };
    assert_eq!(pw.String(), "a%20b:c%3Ad");
    assert_eq!(pw.Username(), "a b");
}

#[test]
fn url_json_fromstr_display() {
    let u = MustParseHTTPURL("http://h:81/p?q=1");
    assert_eq!(format!("{u}"), "http://h:81/p?q=1");
    assert_eq!(u.MarshalJSON().unwrap(), b"\"http://h:81/p?q=1\"");
    assert_eq!(serde_json::to_string(&u).unwrap(), "\"http://h:81/p?q=1\"");
    let parsed: URL = "http://h:81/p?q=1".parse().unwrap();
    assert_eq!(parsed, u);
    let mut back = URL::default();
    back.UnmarshalJSON(b"\"http://h:81/p?q=1\"").unwrap();
    assert_eq!(back, u);
    back.UnmarshalJSON(b"\"\"").unwrap();
    assert_eq!(back, URL::default());
    assert!(back.UnmarshalJSON(b"\"http://\"").is_err());
    assert!(back.UnmarshalJSON(b"1").is_err());
    assert_eq!(serde_json::from_str::<URL>("\"\"").unwrap(), URL::default());
    assert_eq!(serde_json::from_str::<URL>("\"http://h\"").unwrap().Host, "h");
    assert!(serde_json::from_str::<URL>("\"http://\"").is_err());
    assert!("http://".parse::<URL>().is_err());
}

#[test]
fn join_path() {
    let u = MustParseHTTPURL("http://h/base/");
    assert_eq!(u.JoinPath(&["a", "../b", "c/"]).Path, "/base/b/c/");
    assert_eq!(u.JoinPath(&[]).Path, "/base/");
    let root = URL { Scheme: "http".into(), Host: "h".into(), ..Default::default() };
    assert_eq!(root.JoinPath(&["x"]).Path, "/x", "a hosted URL without a path gets a rooted one");
    let rel = URL { Path: "a".into(), ..Default::default() };
    assert_eq!(rel.JoinPath(&["..", ".."]).Path, "..");
    assert_eq!(rel.JoinPath(&["b"]).Path, "a/b");
    let mut with_raw = MustParseHTTPURL("http://h/a%2Fb");
    assert!(!with_raw.RawPath.is_empty());
    with_raw = with_raw.JoinPath(&["c"]);
    assert!(with_raw.RawPath.is_empty(), "RawPath is reset");
    assert_eq!(URL::default().JoinPath(&[]).Path, "");
}

#[test]
fn parse_query_semantics() {
    let q = ParseQuery("a=1&b&c=%20x&a=2&&d=%zz&e=1;f=2&g+h=i+j");
    assert_eq!(q["a"], vec!["1", "2"]);
    assert_eq!(q["b"], vec![""]);
    assert_eq!(q["c"], vec![" x"]);
    assert!(!q.contains_key("d"), "undecodable pairs are skipped");
    assert!(!q.contains_key("e") && !q.contains_key("f"), "semicolons are rejected like Go does");
    assert_eq!(q["g h"], vec!["i j"]);
    assert!(ParseQuery("").is_empty());
    let bad_key = ParseQuery("%zz=1&ok=2");
    assert_eq!(bad_key.len(), 1);
}

// ---- error classification ----

fn io(kind: ErrorKind) -> anyhow::Error {
    err(IoError::new(kind, "x"))
}

#[test]
fn conn_refused_detection() {
    assert!(IsConnRefusedErr(&io(ErrorKind::ConnectionRefused)));
    assert!(IsConnRefusedErr(&err(IoError::from_raw_os_error(111))));
    assert!(IsConnRefusedErr(&anyhow::anyhow!("dial tcp: Connection Refused")));
    assert!(IsConnRefusedErr(&anyhow::anyhow!("No connection could be made because the target machine actively refused it")));
    assert!(IsConnRefusedErr(&io(ErrorKind::Other).context("wrapped").context("refused: connection refused")));
    assert!(!IsConnRefusedErr(&io(ErrorKind::NotFound)));
    assert!(!IsConnRefusedErr(&anyhow::anyhow!("something else")));
}

#[test]
fn conn_reset_detection() {
    assert!(IsConnResetErr(&io(ErrorKind::ConnectionReset)));
    assert!(IsConnResetErr(&err(IoError::from_raw_os_error(104))));
    assert!(IsConnResetErr(&anyhow::anyhow!("read: connection reset by peer")));
    assert!(IsConnResetErr(&anyhow::anyhow!("An existing connection was forcibly closed by the remote host")));
    assert!(!IsConnResetErr(&io(ErrorKind::BrokenPipe)));
    assert!(!IsConnResetErr(&anyhow::anyhow!("nope")));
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
        assert!(IsNetworkOrHostDown(&io(k), false), "{k:?}");
        assert!(IsNetworkOrHostDown(&io(k), true), "{k:?} counts as down even when timeouts are expected");
    }
    assert!(!IsNetworkOrHostDown(&io(ErrorKind::NotFound), false));
    assert!(!IsNetworkOrHostDown(&io(ErrorKind::PermissionDenied), true));
}

#[test]
fn timeouts_depend_on_expect_timeouts() {
    assert!(IsNetworkOrHostDown(&io(ErrorKind::TimedOut), false));
    assert!(!IsNetworkOrHostDown(&io(ErrorKind::TimedOut), true));
    // textual timeouts
    assert!(IsNetworkOrHostDown(&anyhow::anyhow!("dial tcp: i/o timeout"), true), "an i/o timeout is a network failure either way");
    assert!(IsNetworkOrHostDown(&anyhow::anyhow!("net/http: TLS handshake timeout"), true));
    assert!(IsNetworkOrHostDown(&anyhow::anyhow!("operation timed out"), false));
    assert!(!IsNetworkOrHostDown(&anyhow::anyhow!("operation timed out"), true));
    assert!(!IsNetworkOrHostDown(&anyhow::anyhow!("context deadline exceeded"), true));
    assert!(IsNetworkOrHostDown(&anyhow::anyhow!("context deadline exceeded"), false));
    // an Elapsed error from tokio::time::timeout
    let rt = tokio::runtime::Builder::new_current_thread().enable_time().start_paused(true).build().unwrap();
    let elapsed = || rt.block_on(async { tokio::time::timeout(std::time::Duration::from_millis(1), std::future::pending::<()>()).await.unwrap_err() });
    assert!(IsNetworkOrHostDown(&err(elapsed()), false));
    assert!(!IsNetworkOrHostDown(&err(elapsed()), true));
}

#[test]
fn cancellation_is_never_a_network_failure() {
    for msg in ["context canceled", "operation canceled", "request canceled", "read: connection reset by peer: context canceled"] {
        assert!(!IsNetworkOrHostDown(&anyhow::anyhow!(msg), false), "{msg}");
    }
}

#[test]
fn network_down_by_message() {
    for msg in [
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
        assert!(IsNetworkOrHostDown(&anyhow::anyhow!(msg), false), "{msg}");
    }
    assert!(!IsNetworkOrHostDown(&anyhow::anyhow!("permission denied"), false));
}

#[tokio::test]
async fn reqwest_errors_are_classified() {
    // connection refused on a closed local port
    let port = MustGetFreePort().0;
    let e = reqwest::Client::new().get(format!("http://127.0.0.1:{port}/")).send().await.unwrap_err();
    assert!(e.is_connect());
    let any = anyhow::Error::new(e);
    assert!(IsNetworkOrHostDown(&any, true));
    assert!(IsConnRefusedErr(&any));
    // a client-side timeout against a listener that never answers
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    let e = reqwest::Client::builder()
        .timeout(std::time::Duration::from_millis(50))
        .build()
        .unwrap()
        .get(format!("http://{addr}/"))
        .send()
        .await
        .unwrap_err();
    assert!(e.is_timeout());
    let any = anyhow::Error::new(e);
    assert!(IsNetworkOrHostDown(&any, false));
    assert!(!IsNetworkOrHostDown(&any, true));
    // a reqwest error that is neither connect nor timeout (builder error) is not a network failure
    let e = reqwest::Client::new().get("http://[::1").send().await.unwrap_err();
    assert!(!IsNetworkOrHostDown(&anyhow::Error::new(e), false));
    drop(l);
}

#[test]
fn canonical_raw_paths_may_contain_sub_delimiters_and_must_not_contain_unencoded_specials() {
    // sub-delims and ':' are legal in an encoded path
    let u = ParseGoURL("http://h/a%2Fb:c;d=e,f!g(h)*'$&+@").unwrap();
    assert_eq!(u.Path, "/a/b:c;d=e,f!g(h)*'$&+@");
    assert_eq!(u.RawPath, "/a%2Fb:c;d=e,f!g(h)*'$&+@");
    assert_eq!(u.EscapedPath(), "/a%2Fb:c;d=e,f!g(h)*'$&+@");
    // brackets are accepted in a raw path as well (the path itself is escaped when it is printed)
    let mut v = u.clone();
    v.Path = "/x[1]/y".into();
    v.RawPath = "/x[1]/y".into();
    assert_eq!(v.EscapedPath(), "/x[1]/y");
    // a raw path with a character that must be escaped is ignored
    v.RawPath = "/x y".into();
    v.Path = "/x y".into();
    assert_eq!(v.EscapedPath(), "/x%20y");
}

#[test]
fn bad_ports_after_a_bracketed_host_are_rejected() {
    let e = ParseGoURL("http://[::1]x/").unwrap_err().to_string();
    assert!(e.contains("invalid port \"x\" after host"), "{e}");
    let e = ParseGoURL("http://[::1]:8a/").unwrap_err().to_string();
    assert!(e.contains("invalid port \":8a\" after host"), "{e}");
    assert_eq!(ParseGoURL("http://[::1]:80/").unwrap().Host, "[::1]:80");
    // an IPv6 zone is unescaped piecewise
    assert_eq!(ParseGoURL("http://[fe80::1%25en0]:80/").unwrap().Host, "[fe80::1%en0]:80");
}

#[test]
fn raw_fragments_are_kept_when_the_escaping_is_not_canonical() {
    let u = ParseGoURL("http://h/p#a%2Fb").unwrap();
    assert_eq!(u.Fragment, "a/b");
    assert_eq!(u.RawFragment, "a%2Fb");
    assert_eq!(u.String(), "http://h/p#a%2Fb");
    let plain = ParseGoURL("http://h/p#abc").unwrap();
    assert_eq!(plain.RawFragment, "");
}

#[test]
fn parent_references_are_cleaned_but_never_climb_above_a_relative_root() {
    assert_eq!(ParseURL("../../x").unwrap().Path, "../../x");
    assert_eq!(ParseURL("a/../../x").unwrap().Path, "../x");
    assert_eq!(ParseURL("/../x").unwrap().Path, "/x");
    assert_eq!(ParseURL("http://h/a/b/../../../c").unwrap().Path, "/c");
}

#[test]
fn urls_with_only_a_scheme_or_only_userinfo_print_without_an_authority_marker() {
    assert_eq!(URL { Scheme: "x".into(), ..Default::default() }.String(), "x:");
    let user = URL { Scheme: "x".into(), User: Some(Userinfo { username: "u".into(), password: None }), ..Default::default() };
    assert_eq!(user.String(), "x://u@");
}

#[test]
fn escape_errors_in_userinfo_and_ipv6_zones_are_reported() {
    for bad in ["http://%zz@h/", "http://u:%zz@h/", "http://[a%zz%25b]/", "http://[a%25%zz]/"] {
        let e = ParseGoURL(bad).unwrap_err().to_string();
        assert!(e.contains("invalid URL escape"), "{bad}: {e}");
    }
}

#[test]
fn json_decoding_rejects_non_strings() {
    assert!(serde_json::from_str::<Host>("5").is_err());
    assert!(serde_json::from_str::<URL>("[]").is_err());
}

#[test]
fn join_path_never_climbs_above_the_root() {
    let u = MustParseHTTPURL("http://h/x");
    assert_eq!(u.JoinPath(&["../.."]).Path, "/");
    assert_eq!(u.JoinPath(&["../../a"]).Path, "/a");
}
