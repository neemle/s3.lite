use super::*;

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
    use super::super::super::super::CONTROL_TYPE_PAGING;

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

    assert!(is_error_with_code(&error, super::super::ERROR_FILTER_COMPILE));
    assert!(wire.lock().unwrap().is_empty());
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
