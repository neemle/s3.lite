//! Contract tests of `net::{split_host_port, join_host_port}`.
use s3lite_kernel::domain::kernel::net::{join_host_port, split_host_port, HostPortError, HostPortProblem, JoinHostPort, SplitHostPort};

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
        ("[a]b]:80", UnexpectedCloseBracket),
    ];
    for (input, problem) in bad {
        let err = split_host_port(input).unwrap_err();
        assert_eq!(err, HostPortError { addr: input.to_string(), problem }, "{input:?}");
        assert!(err.to_string().starts_with(&format!("address {input}: ")), "{err}");
    }
    assert_eq!(split_host_port("[::1").unwrap_err().to_string(), "address [::1: missing ']' in address");
    assert_eq!(split_host_port("x").unwrap_err().to_string(), "address x: missing port in address");
    assert_eq!(split_host_port("::1").unwrap_err().to_string(), "address ::1: too many colons in address");
    assert_eq!(split_host_port("a]:1").unwrap_err().to_string(), "address a]:1: unexpected ']' in address");
    assert_eq!(split_host_port("a[:1").unwrap_err().to_string(), "address a[:1: unexpected '[' in address");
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
    assert_eq!(SplitHostPort("[::1]:9000").unwrap(), ("::1".to_string(), "9000".to_string()));
    assert!(SplitHostPort("nope").unwrap_err().to_string().contains("missing port"));
    assert_eq!(JoinHostPort("::1", "1"), "[::1]:1");
}
