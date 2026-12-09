use super::*;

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
