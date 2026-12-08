//! Contract tests of `net::{split_host_port, join_host_port}`.
use s3lite_kernel::domain::kernel::net::{join_host_port, split_host_port, HostPortError, HostPortProblem, join_host_and_port, split_host_and_port};

#[test]
fn splits_every_accepted_shape() {
    let ok = [
        ("host:80", ("host", "80")), ("host%zone:80", ("host%zone", "80")), ("[::1]:9000", ("::1", "9000")),
        ("[fe80::1%eth0]:443", ("fe80::1%eth0", "443")), (":80", ("", "80")), ("1.2.3.4:", ("1.2.3.4", "")),
        ("[]:1", ("", "1")), ("host:http", ("host", "http")),
    ];
    for (input, want) in ok {
        assert_eq!(split_host_port(input).unwrap(), want, "{input:?}");
    }
}

#[test]
fn reports_the_structure_problem_of_a_malformed_address() {
    use HostPortProblem::*;
    let bad = [
        ("host", MissingPort), ("", MissingPort), ("::1", TooManyColons), ("a:b:80", TooManyColons), ("[::1]", MissingPort),
        ("[::1", MissingBracket), ("[::1]x:80", MissingPort), ("[::1]:80:90", TooManyColons), ("[::1]x", MissingPort),
        ("ho[st:80", UnexpectedOpenBracket), ("host]:80", UnexpectedCloseBracket), ("[a[b]:80", UnexpectedOpenBracket),
        ("[a]b]:80", MissingPort),
    ];
    for (input, problem) in bad {
        let error = split_host_port(input).unwrap_err();
        assert_eq!(error, HostPortError { addr: input.to_string(), problem }, "{input:?}");
        assert!(input.is_empty() || error.to_string().starts_with(&format!("address {input}: ")), "{error}");
    }
    assert_eq!(split_host_port("[::1").unwrap_err().to_string(), "address [::1: missing ']' in address");
    assert_eq!(split_host_port("x").unwrap_err().to_string(), "address x: missing port in address");
    assert_eq!(split_host_port("::1").unwrap_err().to_string(), "address ::1: too many colons in address");
    assert_eq!(split_host_port("a]:1").unwrap_err().to_string(), "address a]:1: unexpected ']' in address");
    assert_eq!(split_host_port("a[:1").unwrap_err().to_string(), "address a[:1: unexpected '[' in address");
    assert_eq!(split_host_port("").unwrap_err().to_string(), "missing port in address");
}

/// The answers of the reference implementation (`net.SplitHostPort`, the reference:1.27.4) for the same
/// inputs.
#[test]
fn error_texts_equal_the_reference() {
    let reference = [
        ("host", "address host: missing port in address"), ("", "missing port in address"),
        ("::1", "address ::1: too many colons in address"), ("a:b:80", "address a:b:80: too many colons in address"),
        ("[::1]", "address [::1]: missing port in address"), ("[::1", "address [::1: missing ']' in address"),
        ("[::1]x:80", "address [::1]x:80: missing port in address"),
        ("[::1]:80:90", "address [::1]:80:90: too many colons in address"), ("[::1]x", "address [::1]x: missing port in address"),
        ("ho[st:80", "address ho[st:80: unexpected '[' in address"), ("host]:80", "address host]:80: unexpected ']' in address"),
        ("[a[b]:80", "address [a[b]:80: unexpected '[' in address"), ("[a]b]:80", "address [a]b]:80: missing port in address"),
        ("a]:1", "address a]:1: unexpected ']' in address"), ("a[:1", "address a[:1: unexpected '[' in address"),
    ];
    for (input, text) in reference {
        assert_eq!(split_host_port(input).unwrap_err().to_string(), text, "{input:?}");
    }
}

#[test]
fn joins_and_brackets_ipv6_literals() {
    assert_eq!(join_host_port("host", "80"), "host:80");
    assert_eq!(join_host_port("::1", "80"), "[::1]:80");
    assert_eq!(join_host_port("", "9001"), ":9001");
    for (host, port) in [("example.com", "443"), ("2001:db8::1", "9000"), ("", "1")] {
        let joined = join_host_port(host, port);
        assert_eq!(split_host_port(&joined).unwrap(), (host, port));
    }
}

#[test]
fn owning_wrappers_agree_with_the_borrowing_functions() {
    assert_eq!(split_host_and_port("[::1]:9000").unwrap(), ("::1".to_string(), "9000".to_string()));
    assert!(split_host_and_port("nope").unwrap_err().to_string().contains("missing port"));
    assert_eq!(join_host_and_port("::1", "1"), "[::1]:1");
}
