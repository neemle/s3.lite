use super::super::decode_enc::decode_elem;
use super::super::tls_dial::{handshake_with_timeout, split_url, tls_config_with_roots};
use super::super::transport_tests::CapturedStream;
use super::super::{
    Conn, Control, ControlString, ERROR_FILTER_COMPILE, ERROR_NETWORK, ERROR_UNEXPECTED_RESPONSE,
    LDAP_RESULT_INVALID_CREDENTIALS, LDAP_RESULT_TIMEOUT, SearchRequest, compile_filter, dial,
    dial_tls, get_ldap_error, is_error_with_code,
};
use s3lite_testkit::ldap_server::{ber, fake};
use std::cell::Cell;
use std::io::{self, Read, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[path = "response_tests.rs"]
mod response_tests;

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
fn directory_filter_comparisons_encode_the_requested_matching_operation() {
    for (filter, tag, attribute, assertion) in [
        ("(uidNumber>=1000)", 0xa5, "uidNumber", "1000"),
        ("(uidNumber<=1999)", 0xa6, "uidNumber", "1999"),
        ("(cn~=Anne)", 0xa8, "cn", "Anne"),
    ] {
        let encoded = compile_filter(filter).unwrap();
        let (node, remainder) = decode_elem(&encoded).unwrap();
        assert!(remainder.is_empty());
        assert_eq!(node.tag, tag, "{filter}");
        let fields = node.children().unwrap();
        assert_eq!(fields[0].content, attribute.as_bytes());
        assert_eq!(fields[1].content, assertion.as_bytes());
    }
    let encoded = compile_filter("(cn:=Anne)").unwrap();
    let fields = decode_elem(&encoded).unwrap().0.children().unwrap();
    assert_eq!(fields.iter().map(|field| field.tag).collect::<Vec<_>>(), [0x82, 0x83]);
}

#[test]
fn invalid_filter_templates_explain_the_syntax_problem() {
    for (filter, expected) in [
        ("", "does not start with"),
        ("(uid=alice)(cn=Ana)", "extra at end"),
        ("(&(uid=alice)missing)", "expected ')'"),
        ("(uid)", "error parsing filter"),
        ("(&(uid))", "error parsing filter"),
        ("(!(uid))", "error parsing filter"),
        ("((uid))", "error parsing filter"),
        ("((uid=alice)", "unexpected end of filter"),
        ("(", "error reading rune at position 1"),
        ("(displayName\u{fffd}=Anne)", "error reading rune"),
        (r"(uid=\A)", "missing characters for escape"),
        (r"(uid=\)", "invalid characters for escape in filter: EOF"),
        (r"(cn=Al*\G0)", "invalid characters for escape"),
        (r"(cn:=Al\G0)", "invalid characters for escape"),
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

struct DelayedReply {
    timed_out: bool,
    stream: CapturedStream,
}

impl Read for DelayedReply {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if !std::mem::replace(&mut self.timed_out, true) {
            return Err(io::ErrorKind::TimedOut.into());
        }
        self.stream.read(buffer)
    }
}

impl Write for DelayedReply {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.stream.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

impl DelayedReply {
    fn connect(replies: Vec<u8>) -> Conn {
        Conn::with_test_stream(Self { timed_out: false, stream: CapturedStream::new(replies, Arc::default()) })
    }
}

#[test]
fn bind_ignores_a_late_response_to_an_earlier_request() {
    let replies = [
        fake::message(1, fake::result_op(0x61, 0, "", ""), Vec::new()),
        fake::message(2, fake::result_op(0x61, 49, "dc=example", "account disabled"), Vec::new()),
    ].concat();
    let mut connection = DelayedReply::connect(replies);
    let timeout = connection.bind("cn=lookup,dc=example", "fixture").unwrap_err();
    assert!(is_error_with_code(&timeout, LDAP_RESULT_TIMEOUT));

    let error = connection.bind("uid=alice,dc=example", "fixture").unwrap_err();

    let ldap_error = get_ldap_error(&error).unwrap();
    assert_eq!(ldap_error.result_code, LDAP_RESULT_INVALID_CREDENTIALS);
    assert_eq!(ldap_error.matched_dn, "dc=example");
    assert_eq!(ldap_error.unwrap(), Some("account disabled"));
}

#[test]
fn search_ignores_a_late_completion_after_the_request_timed_out() {
    let replies = [
        fake::message(1, fake::result_op(0x65, 50, "dc=example", "insufficient access"), Vec::new()),
        fake::message(2, fake::result_op(0x65, 0, "", ""), Vec::new()),
    ].concat();
    let mut connection = DelayedReply::connect(replies);
    let request = SearchRequest { base_dn: "dc=example".into(), filter: "(uid=alice)".into(), ..Default::default() };

    assert!(is_error_with_code(&connection.search_entries(&request).unwrap_err(), LDAP_RESULT_TIMEOUT));

    let current = connection.search_entries(&request).unwrap();
    assert!(current.entries.is_empty());
}

#[test]
fn bind_rejects_a_response_for_the_wrong_operation() {
    let search_done = fake::message(1, fake::result_op(0x65, 0, "", ""), Vec::new());
    let mut connection = Conn::with_test_stream(CapturedStream::new(search_done, Arc::default()));

    let error = connection.bind("cn=lookup,dc=example", "fixture").unwrap_err();

    assert!(is_error_with_code(&error, ERROR_UNEXPECTED_RESPONSE));
    assert!(error.to_string().contains("unexpected response op 0x65"));
}

#[test]
fn search_encodes_controls_with_and_without_an_optional_value() {
    const PROXY_AUTHORIZATION: &str = "2.16.840.1.113730.3.4.18";
    const MANAGE_DSA_IT: &str = "2.16.840.1.113730.3.4.2";
    struct UnsupportedControl;

    impl Control for UnsupportedControl {
        fn get_control_type(&self) -> String {
            "1.3.6.1.1.12".into()
        }
    }

    let authorization = "dn:uid=alice,dc=example";
    let requests = Arc::new(Mutex::new(Vec::new()));
    let search_done = fake::message(1, fake::result_op(0x65, 0, "", ""), Vec::new());
    let mut connection = Conn::with_test_stream(CapturedStream::new(search_done, requests.clone()));
    let search = SearchRequest {
        base_dn: "dc=example".into(),
        filter: "(uid=alice)".into(),
        controls: vec![
            Box::new(UnsupportedControl),
            Box::new(ControlString {
                control_type: PROXY_AUTHORIZATION.into(),
                criticality: true,
                control_value: authorization.into(),
            }),
            Box::new(ControlString { control_type: MANAGE_DSA_IT.into(), ..Default::default() }),
        ],
        ..Default::default()
    };

    assert!(connection.search_entries(&search).unwrap().entries.is_empty());

    let request = requests.lock().unwrap();
    let (message, length) = ber::parse(&request).unwrap();
    assert_eq!(length, request.len());
    let fields = message.kids();
    let controls = fields[2].kids();
    assert_eq!(controls.len(), 2);
    let proxy = controls[0].kids();
    assert_eq!(proxy[0].text(), PROXY_AUTHORIZATION);
    assert_eq!((proxy[1].tag, proxy[1].content.as_slice()), (0x01, &[0xff][..]));
    assert_eq!(proxy[2].text(), authorization);
    let manage_dsa_it = controls[1].kids();
    assert_eq!(manage_dsa_it.len(), 1);
    assert_eq!(manage_dsa_it[0].text(), MANAGE_DSA_IT);
}

#[test]
fn paged_search_returns_references_when_the_server_ignores_paging() {
    let referral = "ldap://replica.example/dc=example";
    let reference = ber::tlv(0x73, &ber::oct(0x04, referral.as_bytes()));
    let replies = [
        fake::message(1, reference, Vec::new()),
        fake::message(1, fake::result_op(0x65, 0, "", ""), Vec::new()),
    ].concat();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let mut connection = Conn::with_test_stream(CapturedStream::new(replies, requests.clone()));
    let search = SearchRequest { base_dn: "dc=example".into(), filter: "(uid=alice)".into(), ..Default::default() };

    let result = connection.search_with_paging(&search, 10).unwrap();

    assert_eq!(result.referrals, [referral]);
    assert!(result.controls.is_empty());
    let request = requests.lock().unwrap();
    assert_eq!(ber::parse(&request).unwrap().1, request.len());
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

    for (url, detail) in [
        ("ldapi:///var/run/ldapi", "unix socket"),
        ("ldap://:389", "empty host"),
        ("ldap://[2001:db8::24", "invalid URL"),
    ] {
        let error = split_url(url).unwrap_err();
        assert!(is_error_with_code(&error, ERROR_NETWORK));
        assert!(error.to_string().contains(detail), "{error}");
    }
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

#[test]
fn ldaps_reports_an_error_arming_or_clearing_the_handshake_deadline() {
    let timeout = Duration::from_secs(30);
    for failure_at in [Some(timeout), None] {
        let mut handshakes = 0;
        let error = handshake_with_timeout(
            &mut handshakes,
            Some(timeout),
            |_, current| {
                if current == failure_at {
                    return Err(io::Error::new(io::ErrorKind::InvalidInput, "socket rejected the deadline"));
                }
                Ok(())
            },
            |count| {
                *count += 1;
                Ok(())
            },
        ).unwrap_err();

        assert!(is_error_with_code(&error, super::super::LDAP_RESULT_CONNECT_ERROR));
        assert!(error.to_string().contains("socket rejected the deadline"));
        assert_eq!(handshakes, usize::from(failure_at.is_none()));
    }
}
