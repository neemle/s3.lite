use super::super::decode_enc::decode_elem;
use super::super::tls_dial::{handshake_with_timeout, split_url, tls_config_with_roots};
use super::super::{
    Conn, ERROR_FILTER_COMPILE, ERROR_NETWORK, LDAP_RESULT_TIMEOUT, compile_filter, dial, dial_tls, is_error_with_code,
};
use std::cell::Cell;
use std::io::{self, Read, Write};
use std::time::Duration;

#[test]
fn ldap_filters_encode_negation_and_extensible_assertions() {
    let negated = compile_filter("(!(uid=alice))").unwrap();
    let (outer, _) = decode_elem(&negated).unwrap();
    assert_eq!(outer.tag, 0xa2);
    let equality = outer.children().unwrap();
    assert_eq!(equality[0].tag, 0xa3);
    let operands = equality[0].children().unwrap();
    assert_eq!(operands[0].content, b"uid");
    assert_eq!(operands[1].content, b"alice");

    let assertion = compile_filter("(cn:dn:caseIgnoreMatch:=Ana)").unwrap();
    let (outer, _) = decode_elem(&assertion).unwrap();
    assert_eq!(outer.tag, 0xa9);
    let components: Vec<_> = outer
        .children()
        .unwrap()
        .into_iter()
        .map(|part| (part.tag, part.content))
        .collect();
    assert_eq!(
        components,
        [
            (0x81, b"caseIgnoreMatch".as_slice()),
            (0x82, b"cn".as_slice()),
            (0x83, b"Ana".as_slice()),
            (0x84, &[0xff]),
        ],
    );

    let matching_rule = compile_filter("(:caseIgnoreMatch:=Ana)").unwrap();
    let (outer, _) = decode_elem(&matching_rule).unwrap();
    let tags: Vec<_> = outer.children().unwrap().into_iter().map(|part| part.tag).collect();
    assert_eq!(tags, [0x81, 0x83]);
}

#[test]
fn invalid_filter_templates_explain_the_syntax_problem() {
    for (filter, expected) in [
        ("(uid=alice)(cn=Ana)", "extra at end"),
        ("(&(uid=alice)missing)", "expected ')'"),
        ("(uid)", "error parsing filter"),
        (r"(uid=\A)", "missing characters for escape"),
        (r"(uid=\)", "invalid characters for escape in filter: EOF"),
    ] {
        let error = compile_filter(filter).unwrap_err();
        assert!(is_error_with_code(&error, ERROR_FILTER_COMPILE));
        assert!(error.to_string().contains(expected), "{filter}: {error}");
    }
}

struct FailedRead(io::ErrorKind);

impl Read for FailedRead {
    fn read(&mut self, _buffer: &mut [u8]) -> io::Result<usize> {
        Err(self.0.into())
    }
}

impl Write for FailedRead {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        Ok(buffer.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn ldap_client_distinguishes_a_timeout_from_a_disconnected_service() {
    for (kind, code, explanation) in [
        (io::ErrorKind::TimedOut, LDAP_RESULT_TIMEOUT, "connection timed out"),
        (io::ErrorKind::ConnectionReset, ERROR_NETWORK, "could not read response"),
    ] {
        let mut conn = Conn::with_test_stream(FailedRead(kind));
        let error = conn.bind("uid=alice,dc=example", "fixture").unwrap_err();
        assert!(is_error_with_code(&error, code));
        assert!(error.to_string().contains(explanation));
    }
}

#[test]
fn direct_ldap_dial_rejects_invalid_addresses_before_connecting() {
    let roots = tls_config_with_roots(rustls::RootCertStore::empty());
    for error in [
        dial("udp", "directory.example:389").unwrap_err(),
        dial_tls("udp", "directory.example:636", roots.clone()).unwrap_err(),
    ] {
        assert!(is_error_with_code(&error, ERROR_NETWORK));
        assert!(error.to_string().contains("unsupported network"));
    }

    for error in [
        dial("tcp", "directory.example:not-a-port").unwrap_err(),
        dial_tls("tcp", "directory.example:not-a-port", roots).unwrap_err(),
    ] {
        assert!(is_error_with_code(&error, ERROR_NETWORK));
        assert!(error.to_string().contains("invalid digit"));
    }
}

#[test]
fn ldap_urls_only_use_the_default_ipv6_port_when_it_is_omitted() {
    let (_, host, port) = split_url("ldaps://[2001:db8::24]").unwrap();
    assert_eq!(host, "2001:db8::24");
    assert_eq!(port, 636);
    let (_, _, port) = split_url("ldaps://[2001:db8::24]:1636").unwrap();
    assert_eq!(port, 1636);

    for url in ["ldaps://[2001:db8::24]:1636x", "ldaps://[2001:db8::24]:65536"] {
        let error = split_url(url).unwrap_err();
        assert!(is_error_with_code(&error, ERROR_NETWORK));
        assert!(error.to_string().contains("invalid port"));
    }
    let error = split_url("ldaps://[2001:db8::24]1636").unwrap_err();
    assert!(is_error_with_code(&error, ERROR_NETWORK));
    assert!(error.to_string().contains("invalid URL"));
}

#[test]
fn ldaps_applies_the_connect_timeout_during_the_handshake() {
    let timeout = Duration::from_secs(30);
    let mut socket_timeout = Cell::new(None);

    handshake_with_timeout(
        &mut socket_timeout,
        Some(timeout),
        |socket, value| {
            socket.set(value);
            Ok(())
        },
        |socket| {
            assert_eq!(socket.get(), Some(timeout));
            Ok(())
        },
    )
    .unwrap();

    assert_eq!(socket_timeout.get(), None);
}
