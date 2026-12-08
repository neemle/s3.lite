use super::*;
use anyhow::anyhow;
use std::io::{self, ErrorKind};
use std::time::Duration;

#[test]
fn request_failure_flags_distinguish_connect_failures_from_expected_response_deadlines() {
    use super::err_conn::request_error_verdict;

    assert_eq!(request_error_verdict(true, false, true), Some(true));
    assert_eq!(request_error_verdict(true, true, true), Some(true));
    assert_eq!(request_error_verdict(false, true, true), Some(false));
    assert_eq!(request_error_verdict(false, true, false), Some(true));
    assert_eq!(request_error_verdict(false, false, true), None);

    let decode_error = anyhow::Error::from(io::Error::new(ErrorKind::InvalidData, "decode stored metadata"));
    assert!(!is_network_or_host_down(&decode_error, false));
}

#[test]
fn a_url_built_from_an_invalid_endpoint_keeps_the_host_for_diagnostics() {
    let endpoint = URL { scheme: "http".into(), host: "[2001:db8::a".into(), ..Default::default() };
    assert_eq!(endpoint.hostname(), "[2001:db8::a");
    assert!(endpoint.port().is_empty());
    assert_eq!(endpoint.string(), endpoint.wire_string());
    assert!(parse_host(&endpoint.host).is_err());
}

#[test]
fn addresses_with_an_optional_port_keep_the_interface_and_validate_each_dns_label() {
    let configured = parse_host("[fe80::20%storage1]:https").unwrap();
    assert_eq!(configured.name, "fe80::20%storage1");
    assert!(configured.is_port_set);
    assert_eq!(configured.port, 443_u16);
    assert_eq!(configured.string(), "[fe80::20%storage1]:443");
    assert_eq!(format!("{configured}"), "[fe80::20%storage1]:443");
    let saved = serde_json::to_string(&configured).unwrap();
    assert_eq!(serde_json::from_str::<Host>(&saved).unwrap(), configured);

    assert!(serde_json::from_str::<Host>("\"\"").unwrap().is_blank());
    assert!(serde_json::from_str::<Host>("21").is_err());
    assert!(serde_json::from_str::<Host>(r#""bad_host""#).is_err());
    assert_eq!(must_parse_host("archive-east.example.").string(), "archive-east.example.");
    let local = parse_host(":0").unwrap();
    assert!(local.is_blank() && local.is_port_set);
    assert_eq!(local.port, Port(0));

    for (address, diagnosis) in [
        ("", "invalid argument"), ("archive..example", "invalid hostname"),
        ("archive.example:", "invalid port number"), ("archive.example:65536", "port must be between 0 to 65535"),
        ("archive.example:port", "invalid port number"), ("peer]", "missing '[' in host"),
        ("-incorrect.example", "invalid hostname"), ("::1:443", "too many colons"),
    ] {
        assert!(parse_host(address).unwrap_err().to_string().contains(diagnosis), "{address}");
    }
    assert!(parse_host(&["x".repeat(64), "example".into()].join(".")).is_err());
    assert!(parse_host(&vec!["label"; 44].join(".")).is_err());
    assert_eq!(parse_host("192.0.2.20:65535").unwrap().port.to_string(), "65535");
    assert_eq!(parse_port("http").unwrap(), Port::from(80));
    assert_eq!(parse_port("-1").unwrap_err().to_string(), "port must be between 0 to 65535");
}

#[test]
fn the_address_splitter_reports_which_bracket_or_port_separator_is_misplaced() {
    for (raw, why) in [
        ("archive.example", HostPortProblem::MissingPort), ("", HostPortProblem::MissingPort),
        ("[::1", HostPortProblem::MissingBracket), ("[::1]", HostPortProblem::MissingPort),
        ("[::1]duplicate:80", HostPortProblem::MissingPort), ("[::1]:90:10", HostPortProblem::TooManyColons),
        ("archive[:80", HostPortProblem::UnexpectedOpenBracket), ("archive]:80", HostPortProblem::UnexpectedCloseBracket),
        ("[::1]:80]", HostPortProblem::UnexpectedCloseBracket),
    ] {
        let error = split_host_port(raw).unwrap_err();
        assert_eq!(error.problem, why);
        assert_eq!(error.addr, raw);
        if raw.is_empty() {
            assert_eq!(error.to_string(), "missing port in address");
        } else {
            assert!(error.to_string().starts_with(&format!("address {raw}: ")));
        }
    }
    assert_eq!(split_host_port("[fe80::20%storage1]:443").unwrap(), ("fe80::20%storage1", "443"));
    assert_eq!(split_host_and_port("archive.test:123").unwrap(), ("archive.test".into(), "123".into()));
    assert_eq!(join_host_and_port("::1", "8080"), "[::1]:8080");
    assert_eq!(join_host_port("archive.test", "443"), "archive.test:443");
}

#[test]
fn http_endpoint_rendering_keeps_the_escaped_path_query_and_user_information() {
    let endpoint = parse_httpurl("HTTPS://replica:p%40ss&word@archive.example:443/incoming/a%2Fb?tenant=backup+ops&tenant=read#task%2f1").unwrap();
    assert!(endpoint.is_abs() && !endpoint.is_blank());
    assert_eq!(endpoint.hostname(), "archive.example");
    assert_eq!(endpoint.port(), "443");
    let user = endpoint.user.as_ref().unwrap();
    assert_eq!(user.username(), "replica");
    assert_eq!(user.password(), ("p@ss&word".into(), true));
    assert_eq!(endpoint.escaped_path(), "/incoming/a%2Fb");
    assert_eq!(endpoint.query()["tenant"], ["backup ops", "read"]);
    assert_eq!(endpoint.request_uri(), "/incoming/a%2Fb?tenant=backup+ops&tenant=read");
    assert_eq!(endpoint.string(), "https://replica:p%40ss&word@archive.example/incoming/a%2Fb?tenant=backup+ops&tenant=read#task%2f1");
    assert_eq!(format!("{endpoint}"), endpoint.string());
    let wire = serde_json::to_string(&endpoint).unwrap();
    let restored = serde_json::from_str::<URL>(&wire).unwrap();
    assert_eq!(restored.string(), endpoint.string());
    assert_eq!("https://archive.example:9443".parse::<URL>().unwrap().port(), "9443");

    let user_only = parse_wire_url("https://automation@archive.example").unwrap();
    assert_eq!(user_only.user.unwrap().password(), (String::new(), false));
    assert_eq!(serde_json::from_str::<URL>("\"\"").unwrap(), URL::default());
    assert!(serde_json::from_str::<URL>("12").is_err());
    assert!(serde_json::from_str::<URL>(r#""http://[::abc""#).is_err());
    assert!(!URL::default().is_abs());
    assert_eq!(URL::default().request_uri(), "/");
}

#[test]
fn relative_references_and_absolute_urls_canonicalize_only_the_required_components() {
    let relative = parse_wire_url("//reader:token@archive.example/folder/leaf?").unwrap();
    assert!(!relative.is_abs());
    assert_eq!(relative.request_uri(), "/folder/leaf?");
    assert_eq!(relative.string(), "//reader:token@archive.example/folder/leaf?");
    let cleaned = parse_httpurl("http://archive.example:80/one//two/.././").unwrap();
    assert_eq!(cleaned.string(), "http://archive.example/one/");
    assert_eq!(parse_url("../../archive/../other").unwrap().path, "../../other");
    assert_eq!(parse_url("report/..").unwrap().path, ".");
    assert_eq!(parse_wire_url("*").unwrap().escaped_path(), "*");
    let opaque = parse_wire_url("mailto:person@example.org?subject=notice").unwrap();
    assert_eq!(opaque.request_uri(), "person@example.org?subject=notice");
    assert_eq!(opaque.string(), "mailto:person@example.org?subject=notice");
    let relative_segment = URL { path: "backup:jan/summary".into(), ..Default::default() };
    assert_eq!(relative_segment.string(), "./backup:jan/summary");
    let local = parse_wire_url("file:/archive/a#heading").unwrap();
    assert!(local.omit_host);
    assert_eq!(local.string(), "file:/archive/a#heading");
    assert_eq!(parse_wire_url("///a?x=?").unwrap().raw_query, "x=?");
    assert_eq!(parse_wire_url("HTTP+v2://archive.example").unwrap().scheme, "http+v2");
    let scoped = parse_wire_url("http://[fe80::27%25storage0]:8080/p").unwrap();
    assert_eq!(scoped.hostname(), "fe80::27%storage0");
    assert_eq!(scoped.string(), "http://[fe80::27%25storage0]:8080/p");

    let decoded = parse_wire_url("/archive/q [draft]#section%20two").unwrap();
    assert_eq!(decoded.escaped_path(), "/archive/q%20%5Bdraft%5D");
    assert_eq!(decoded.string(), "/archive/q%20%5Bdraft%5D#section%20two");
}

#[test]
fn bracketed_hosts_without_ports_and_relative_object_paths_keep_their_authority() {
    let bare_host = parse_host("[::1]").unwrap();
    assert_eq!(bare_host.name, "::1");
    assert!(!bare_host.is_port_set);

    let loopback = parse_wire_url("http://[::1]/").unwrap();
    assert_eq!(loopback.hostname(), "::1");
    assert_eq!(loopback.port(), "");
    assert_eq!(loopback.string(), "http://[::1]/");
    assert_eq!(parse_wire_url("archive").unwrap().string(), "archive");

    let mut remote = parse_wire_url("https://reader@archive.example").unwrap();
    remote.path = "backup/snapshot".into();
    assert_eq!(remote.string(), "https://reader@archive.example/backup/snapshot");
    assert_eq!(remote.user.unwrap().string(), "reader");

    for bad in ["https://[fe80::%zz%25ext0]/", "https://[fe80::1%25ext%zz]/"] {
        assert!(parse_wire_url(bad).unwrap_err().to_string().contains("invalid URL escape"), "{bad}");
    }
    let error = std::panic::catch_unwind(|| must_parse_host("bad_host")).unwrap_err();
    assert!(crate::panics::panic_message(&*error).contains("invalid hostname"));
}

#[test]
fn file_and_opaque_references_render_without_inventing_an_http_authority() {
    assert_eq!(URL::default().string(), "");
    assert_eq!(parse_wire_url("file:").unwrap().string(), "file:");
    assert_eq!(parse_wire_url("file:///var/archive").unwrap().string(), "file:///var/archive");
    assert_eq!(parse_wire_url("//reader@/archive").unwrap().string(), "//reader@/archive");
    assert_eq!(parse_wire_url("//reader@").unwrap().string(), "//reader@");
    assert_eq!(parse_wire_url("http://localhost/a[1]!$").unwrap().escaped_path(), "/a[1]!$");
    assert_eq!(parse_httpurl("https://archive.example/../../object").unwrap().path, "/object");

    let authority_form = URL { scheme: "https".into(), opaque: "//archive.example/path".into(), ..URL::default() };
    assert_eq!(authority_form.request_uri(), "https://archive.example/path");
    let mut file = parse_wire_url("file:/archive").unwrap();
    file.host = "archive.example".into();
    assert_eq!(file.string(), "file://archive.example/archive");
    file.host.clear();
    file.user = Some(Userinfo { username: "reader".into(), password: None });
    assert_eq!(file.string(), "file://reader@/archive");

    assert!(parse_url("tcp://archive.example").unwrap_err().to_string().contains("invalid port"));
}

#[test]
fn invalid_endpoint_syntax_and_bad_query_parameters_are_rejected_individually() {
    for (url, diagnosis) in [
        ("http://[::1", "missing ']' in host"), ("http://[::1]extra/a", "invalid port"),
        ("http://archive.example:bad-port/a", "invalid port"), ("http://arch_ive.example/a", "invalid hostname"),
        ("http://archive.example:65536/a", "port must be between 0 to 65535"),
        ("https:///missing-server", "scheme appears with empty host"), ("ftp://archive.example:21/", "unexpected scheme"),
        ("http://archive.example/a\nb", "invalid control character"), (":archive", "missing protocol scheme"),
        ("0backup:day/file", "first path segment"), ("http://a b@archive.example", "invalid userinfo"),
        ("http://%zz@archive.example", "invalid URL escape"), ("http://operator:%zz@archive.example", "invalid URL escape"),
        ("http://archive.example/%zz", "invalid URL escape"), ("http://archive.example/a#%zz", "invalid URL escape"),
    ] {
        assert!(parse_httpurl(url).unwrap_err().to_string().contains(diagnosis), "{url:?}");
    }
    let params = parse_query("&tag=blue&tag=dark+green&standalone&bad;delimiter=x&bad=%zz&%zz=wrong&=empty-key");
    assert_eq!(params.len(), 3);
    assert_eq!(params["tag"], ["blue", "dark green"]);
    assert_eq!(params["standalone"], [""]);
    assert_eq!(params[""], ["empty-key"]);
}

#[tokio::test(start_paused = true)]
async fn a_timed_out_request_and_a_disconnected_endpoint_are_classified_by_their_cause() {
    for kind in [ErrorKind::ConnectionRefused, ErrorKind::ConnectionReset, ErrorKind::BrokenPipe, ErrorKind::NetworkUnreachable] {
        let error = anyhow::Error::from(io::Error::from(kind)).context("drive health check");
        assert!(is_network_or_host_down(&error, true));
        assert_eq!(is_conn_refused_err(&error), kind == ErrorKind::ConnectionRefused);
        assert_eq!(is_conn_reset_err(&error), kind == ErrorKind::ConnectionReset);
    }
    for (message, refused, reset) in [("actively refused", true, false), ("forcibly closed by the remote host", false, true), ("unexpected response", false, false)] {
        let error = anyhow!(message);
        assert_eq!(is_conn_refused_err(&error), refused);
        assert_eq!(is_conn_reset_err(&error), reset);
    }
    for error in [anyhow!("context canceled"), anyhow!("malformed header")] {
        assert!(!is_network_or_host_down(&error, false));
    }
    assert!(is_network_or_host_down(&anyhow!("temporary failure in name resolution"), true));
    assert!(is_network_or_host_down(&anyhow!("TLS handshake timeout"), true));
    assert!(!is_network_or_host_down(&anyhow!("deadline exceeded"), true));
    let timeout = anyhow::Error::from(tokio::time::timeout(Duration::from_millis(1), std::future::pending::<()>()).await.unwrap_err());
    assert!(!is_network_or_host_down(&timeout, true));
    assert!(is_network_or_host_down(&timeout, false));
    let io = anyhow::Error::from(io::Error::from(ErrorKind::TimedOut));
    assert!(!is_network_or_host_down(&io, true));
    assert!(is_network_or_host_down(&io, false));
    let invalid = anyhow::Error::from(reqwest::Client::new().get("broken-endpoint").build().unwrap_err());
    assert!(!is_network_or_host_down(&invalid, false));
}
