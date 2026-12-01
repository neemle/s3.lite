use super::{ber, fake, CapturedStream, Conn, SearchRequest, ERROR_NETWORK, ERROR_UNEXPECTED_RESPONSE};
use super::{get_ldap_error, is_error_with_code};
use std::io::{self, Read, Write};
use std::sync::{Arc, Mutex};

fn connection_with_reply(reply: Vec<u8>) -> Conn {
    Conn::with_test_stream(CapturedStream::new(reply, Arc::default()))
}

fn user_search() -> SearchRequest {
    SearchRequest { base_dn: "dc=example".into(), filter: "(uid=alice)".into(), ..Default::default() }
}

#[test]
fn bind_reports_invalid_response_fields() {
    let result = fake::result_op(0x61, 0, "", "");
    let missing_integer = ber::seq(&[ber::tlv(0x02, &[]), result.clone()]);
    let malformed_message = ber::seq(&[vec![0x02]]);
    let malformed_result = fake::message(1, ber::tlv(0x61, &[0x0a]), Vec::new());
    let malformed_code = ber::cat(&[ber::tlv(0x0a, &[]), ber::oct(0x04, b""), ber::oct(0x04, b"")]);
    let malformed_code = fake::message(1, ber::tlv(0x61, &malformed_code), Vec::new());
    for (frame, expected) in [
        (missing_integer, "ber: bad integer length 0"),
        (malformed_message, "ber: short buffer"),
        (malformed_result, "ber: short buffer"),
        (malformed_code, "ber: bad integer length 0"),
    ] {
        let mut connection = connection_with_reply(frame);
        let error = connection.bind("cn=lookup,dc=example", "fixture").unwrap_err();
        assert!(error.to_string().contains(expected), "{error}");
    }

    let reply = ber::seq(&[ber::int(0x02, 1), result, ber::oct(0x04, b"vendor diagnostic")]);
    connection_with_reply(reply).bind("cn=lookup,dc=example", "fixture").unwrap();
}

#[test]
fn ldap_bind_reports_a_long_directory_diagnostic() {
    let detail = "The service account must change its password before binding. Contact the directory administrator to reset the password and verify that the service can read its configured user search base.";
    let response = fake::message(1, fake::result_op(0x61, 49, "dc=example", detail), Vec::new());
    assert_ne!(response[1] & 0x80, 0);
    let mut connection = connection_with_reply(response);

    let error = connection.bind("cn=lookup,dc=example", "fixture").unwrap_err();

    assert_eq!(get_ldap_error(&error).unwrap().unwrap(), Some(detail));
}

#[test]
fn ldap_bind_uses_the_result_name_when_the_server_omits_its_diagnostic() {
    let mut connection = connection_with_reply(fake::message(1, fake::result_op(0x61, 49, "", ""), Vec::new()));

    let error = connection.bind("cn=lookup,dc=example", "fixture").unwrap_err();

    let error = get_ldap_error(&error).unwrap();
    assert_eq!(error.result_code, 49);
    assert_eq!(error.unwrap(), Some("Invalid Credentials"));
}

#[test]
fn ldap_bind_rejects_invalid_message_envelopes_and_results() {
    let missing_operation = ber::seq(&[ber::int(0x02, 1)]);
    let incomplete_result = fake::message(1, ber::tlv(0x61, &ber::int(0x0a, 0)), Vec::new());
    for (reply, expected) in [
        (vec![0x31, 0x00], "unexpected response tag 0x31"),
        (vec![0x30, 0x80], "unsupported BER length"),
        (vec![0x30, 0x85], "unsupported BER length"),
        (vec![0x30, 0x84, 0x04, 0x00, 0x00, 0x01], "response too large"),
        (missing_operation, "malformed LDAPMessage"),
        (incomplete_result, "malformed LDAPResult"),
    ] {
        let mut connection = connection_with_reply(reply);
        let error = connection.bind("cn=lookup,dc=example", "fixture").unwrap_err();
        assert!(is_error_with_code(&error, ERROR_UNEXPECTED_RESPONSE), "{error}");
        assert!(error.to_string().contains(expected), "{error}");
    }
}

#[test]
fn ldap_bind_reports_end_of_stream_inside_a_length_or_payload() {
    for response in [vec![0x30, 0x82, 0x00], vec![0x30, 0x05, 0x02]] {
        let mut connection = connection_with_reply(response);
        let error = connection.bind("cn=lookup,dc=example", "fixture").unwrap_err();

        assert!(is_error_with_code(&error, ERROR_NETWORK));
        assert!(error.to_string().contains("could not read response"));
    }
}

#[test]
fn ldap_search_checks_the_operation_before_returning_a_result() {
    let bind_reply = fake::message(1, fake::result_op(0x61, 0, "", ""), Vec::new());
    let mut connection = connection_with_reply(bind_reply);
    let request = SearchRequest { base_dn: "dc=example".into(), filter: "(uid=alice)".into(), ..Default::default() };

    let error = connection.search_entries(&request).unwrap_err();

    assert!(is_error_with_code(&error, ERROR_UNEXPECTED_RESPONSE));
    assert!(error.to_string().contains("unexpected search response op 0x61"));
}

#[test]
fn search_result_retains_and_displays_a_server_paging_control() {
    use super::super::super::CONTROL_TYPE_PAGING;

    let cookie = b"opaque continuation";
    let response = fake::message(1, fake::result_op(0x65, 0, "", ""), fake::paging_control(cookie));
    let mut connection = connection_with_reply(response);
    let request = SearchRequest { base_dn: "dc=example".into(), filter: "(cn=*)".into(), ..Default::default() };

    let result = connection.search_entries(&request).unwrap();

    let control = result.controls[0].as_control_string().unwrap();
    assert_eq!(control.control_type, CONTROL_TYPE_PAGING);
    assert!(!control.criticality);
    assert!(control.control_value.as_bytes().ends_with(cookie));
    assert!(format!("{result:?}").contains(CONTROL_TYPE_PAGING));
}

#[test]
fn ldap_search_preserves_supported_control_fields_from_a_directory_reply() {
    const SORT_RESPONSE: &str = "1.2.840.113556.1.4.474";
    let sort_value = ber::seq(&[ber::int(0x0a, 0)]);
    let sort = ber::seq(&[
        ber::oct(0x04, SORT_RESPONSE.as_bytes()),
        ber::tlv(0x01, &[0xff]),
        ber::oct(0x04, &sort_value),
        ber::tlv(0x80, b""),
    ]);
    let controls = ber::tlv(0xa0, &ber::cat(&[ber::seq(&[]), sort]));
    let response = fake::message(1, fake::result_op(0x65, 0, "", ""), controls);
    let mut connection = connection_with_reply(response);
    let request = SearchRequest { base_dn: "dc=example".into(), filter: "(cn=*)".into(), ..Default::default() };

    let result = connection.search_entries(&request).unwrap();

    assert_eq!(result.controls.len(), 1);
    let control = result.controls[0].as_control_string().unwrap();
    assert_eq!(control.control_type, SORT_RESPONSE);
    assert!(control.criticality);
    assert_eq!(control.control_value.as_bytes(), sort_value);
}

#[test]
fn paged_search_does_not_retry_when_the_server_omits_the_cookie() {
    use super::super::super::CONTROL_TYPE_PAGING;

    let value_without_cookie = ber::seq(&[ber::int(0x02, 0)]);
    let paging = ber::seq(&[
        ber::oct(0x04, CONTROL_TYPE_PAGING.as_bytes()),
        ber::oct(0x04, &value_without_cookie),
    ]);
    let response = fake::message(1, fake::result_op(0x65, 0, "", ""), ber::tlv(0xa0, &paging));
    let mut connection = connection_with_reply(response);
    let request = SearchRequest { base_dn: "dc=example".into(), filter: "(cn=*)".into(), ..Default::default() };

    let result = connection.search_with_paging(&request, 10).unwrap();

    assert!(result.entries.is_empty());
    assert_eq!(result.controls[0].get_control_type(), CONTROL_TYPE_PAGING);
}

#[test]
fn ldap_search_retains_complete_attributes_from_a_partially_decodable_entry() {
    let incomplete = ber::seq(&[ber::oct(0x04, b"displayName")]);
    let mail = ber::seq(&[ber::oct(0x04, b"mail"), ber::tlv(0x31, &ber::oct(0x04, b"alice@example.net"))]);
    let entry = ber::cat(&[
        ber::oct(0x04, b"uid=alice,dc=example"),
        ber::seq(&[incomplete, mail]),
    ]);
    let replies = [
        fake::message(1, ber::tlv(0x64, &entry), Vec::new()),
        fake::message(1, fake::result_op(0x65, 0, "", ""), Vec::new()),
    ].concat();
    let mut connection = connection_with_reply(replies);
    let request = SearchRequest { base_dn: "dc=example".into(), filter: "(uid=alice)".into(), ..Default::default() };

    let result = connection.search_entries(&request).unwrap();

    assert_eq!(result.entries[0].dn, "uid=alice,dc=example");
    assert_eq!(result.entries[0].attributes.len(), 1);
    assert_eq!(result.entries[0].attributes[0].name, "mail");
    assert_eq!(result.entries[0].attributes[0].values, ["alice@example.net"]);
}

#[test]
fn ldap_search_rejects_a_result_entry_without_its_attributes_list() {
    let partial_entry = ber::tlv(0x64, &ber::oct(0x04, b"uid=alice,dc=example"));
    let response = fake::message(1, partial_entry, Vec::new());
    let mut connection = connection_with_reply(response);
    let request = SearchRequest { base_dn: "dc=example".into(), filter: "(uid=alice)".into(), ..Default::default() };

    let error = connection.search_entries(&request).unwrap_err();

    assert!(is_error_with_code(&error, ERROR_UNEXPECTED_RESPONSE));
    assert!(error.to_string().contains("malformed SearchResultEntry"));
}

#[test]
fn ldap_search_reports_truncated_attributes_and_references() {
    let dn = ber::oct(0x04, b"uid=alice,dc=example");
    let mail = ber::oct(0x04, b"mail");
    let broken_values = ber::seq(&[mail, ber::tlv(0x31, &[0x04])]);
    let malformed_entries = [
        ber::tlv(0x64, &[0x04]),
        ber::tlv(0x64, &[dn.clone(), ber::tlv(0x30, &[0x30])].concat()),
        ber::tlv(0x64, &[dn.clone(), ber::seq(&[ber::tlv(0x30, &[0x04])])].concat()),
        ber::tlv(0x64, &[dn, ber::seq(&[broken_values])].concat()),
        ber::tlv(0x73, &[0x04]),
        ber::tlv(0x65, &[0x0a]),
    ];
    for operation in malformed_entries {
        let reply = fake::message(1, operation, Vec::new());
        let error = connection_with_reply(reply).search_entries(&user_search()).unwrap_err();
        assert_eq!(error.to_string(), "ber: short buffer");
    }
}

#[test]
fn ldap_search_reports_malformed_control_values() {
    use super::super::super::CONTROL_TYPE_PAGING;

    for content in [vec![0x30], ber::tlv(0x30, &[0x04])] {
        let controls = ber::tlv(0xa0, &content);
        let reply = fake::message(1, fake::result_op(0x65, 0, "", ""), controls);
        let error = connection_with_reply(reply).search_entries(&user_search()).unwrap_err();
        assert_eq!(error.to_string(), "ber: short buffer");
    }

    let value = ber::seq(&[ber::oct(0x04, CONTROL_TYPE_PAGING.as_bytes()), ber::oct(0x04, &[0x30])]);
    let controls = ber::tlv(0xa0, &value);
    let reply = fake::message(1, fake::result_op(0x65, 0, "", ""), controls);
    let error = connection_with_reply(reply).search_with_paging(&user_search(), 10).unwrap_err();
    assert_eq!(error.to_string(), "ber: short buffer");
}

#[test]
fn ldap_paging_reports_a_directory_error_on_a_later_page() {
    let replies = [
        fake::message(1, fake::result_op(0x65, 0, "", ""), fake::paging_control(b"continuation")),
        fake::message(2, fake::result_op(0x65, 11, "dc=example", "candidate limit exceeded"), Vec::new()),
    ].concat();

    let error = connection_with_reply(replies).search_with_paging(&user_search(), 10).unwrap_err();

    assert!(is_error_with_code(&error, 11));
    assert!(error.to_string().contains("candidate limit exceeded"));
}

#[test]
fn ldap_search_validates_the_filter_before_writing_a_request() {
    let wire = Arc::new(Mutex::new(Vec::new()));
    let mut connection = Conn::with_test_stream(CapturedStream::new(Vec::new(), wire.clone()));
    let request = SearchRequest { filter: "(uid=alice".into(), ..user_search() };

    let error = connection.search_entries(&request).unwrap_err();

    assert!(is_error_with_code(&error, super::ERROR_FILTER_COMPILE));
    assert!(wire.lock().unwrap().is_empty());
}

struct ClosedPeer;

impl Read for ClosedPeer {
    fn read(&mut self, _bytes: &mut [u8]) -> io::Result<usize> {
        Ok(0)
    }
}

impl Write for ClosedPeer {
    fn write(&mut self, _bytes: &[u8]) -> io::Result<usize> {
        Err(io::ErrorKind::BrokenPipe.into())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn ldap_close_can_be_repeated_after_a_write_failure() {
    let mut connection = Conn::with_test_stream(ClosedPeer);
    let error = connection.bind("cn=lookup,dc=example", "fixture").unwrap_err();
    assert!(is_error_with_code(&error, ERROR_NETWORK));
    assert!(error.to_string().contains("could not send message"));

    connection.close().unwrap();
    connection.close().unwrap();

    assert!(connection.is_closing());
    let error = connection.bind("cn=lookup,dc=example", "fixture").unwrap_err();
    assert!(is_error_with_code(&error, ERROR_NETWORK));
    assert!(error.to_string().contains("connection closed"));
}

#[test]
fn ldap_search_reports_a_disconnected_peer_on_write() {
    let mut connection = Conn::with_test_stream(ClosedPeer);

    let error = connection.search_entries(&user_search()).unwrap_err();

    assert!(is_error_with_code(&error, ERROR_NETWORK));
    assert!(error.to_string().contains("could not send message"));
}

#[test]
fn start_tls_reports_transport_and_result_errors_before_the_handshake() {
    let config = s3lite_testkit::ldap_server::tls::client_config();
    let mut disconnected = Conn::with_test_stream(ClosedPeer);
    let error = disconnected.start_tls(config.clone()).unwrap_err();
    assert!(is_error_with_code(&error, ERROR_NETWORK));
    assert!(error.to_string().contains("could not send message"));

    let error = connection_with_reply(Vec::new()).start_tls(config.clone()).unwrap_err();
    assert!(is_error_with_code(&error, ERROR_NETWORK));
    assert!(error.to_string().contains("could not read response"));

    let reply = fake::message(1, ber::tlv(0x78, &ber::int(0x0a, 0)), Vec::new());
    let error = connection_with_reply(reply).start_tls(config).unwrap_err();
    assert!(is_error_with_code(&error, ERROR_UNEXPECTED_RESPONSE));
    assert!(error.to_string().contains("malformed LDAPResult"));
}
