use super::*;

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
    use super::super::super::super::CONTROL_TYPE_PAGING;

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
    use super::super::super::super::CONTROL_TYPE_PAGING;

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
