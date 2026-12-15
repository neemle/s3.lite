use super::conn_stream::ConnStream;
use super::tls_dial::{connect_any, split_url, tls_server_name};
use super::{
    Conn, DialOpt, Error, ERROR_NETWORK, LDAP_RESULT_CONNECT_ERROR, LDAP_RESULT_INVALID_CREDENTIALS, compile_filter, dial, dial_tls, dial_url,
    get_ldap_error, is_error_with_code,
};
use s3lite_testkit::ldap_server::ber::hex;
use s3lite_testkit::ldap_server::{fake, standard_directory, tls};
use std::net::TcpListener;
use std::time::Duration;

#[test]
fn filter_compile() {
    // (cn=foo) -> equalityMatch(cn, foo)
    assert_eq!(hex(&compile_filter("(cn=foo)").unwrap()), "a3090402636e0403666f6f");
    // (uid=*) -> present
    assert_eq!(hex(&compile_filter("(uid=*)").unwrap()), "8703756964");
    // (&(a=b)(!(c=d)))
    let f = compile_filter("(&(a=b)(!(c=d)))").unwrap();
    assert_eq!(f[0], 0xa0);
    // substrings, extensible, escapes
    assert_eq!(compile_filter("(cn=a*b*c)").unwrap()[0], 0xa4);
    assert_eq!(compile_filter("(member:1.2.840.113556.1.4.1941:=cn=x)").unwrap()[0], 0xa9);
    assert_eq!(hex(&compile_filter("(a=\\28x\\29)").unwrap()), "a3080401610403287829");
    assert!(compile_filter("cn=foo").is_err());
    assert!(compile_filter("(cn=foo").is_err());
    assert!(compile_filter("(cn=fo\\zz)").is_err());
}

#[test]
fn filter_assertions_refuse_the_utf8_replacement_character_but_take_its_escape() {
    let error = compile_filter("(displayName=Marie\u{fffd})").unwrap_err();
    assert!(error.to_string().contains("error reading rune at position"), "{error}");

    assert!(compile_filter(r"(displayName=Marie\ef\bf\bd)").is_ok());
}

#[test]
fn url_split() {
    assert_eq!(split_url("ldap://h").unwrap(), ("ldap".to_string(), "h".to_string(), 389));
    assert_eq!(split_url("ldaps://h:1636").unwrap(), ("ldaps".to_string(), "h".to_string(), 1636));
    assert_eq!(split_url("ldap://[::1]:3890").unwrap().2, 3890);
    assert!(split_url("http://h").is_err());
    assert!(split_url("h:389").is_err());
}

#[test]
fn connect_any_reports_no_resolved_address() {
    let error = connect_any(&[], None).unwrap_err();
    assert_eq!(get_ldap_error(&error).unwrap().result_code, LDAP_RESULT_CONNECT_ERROR);
    assert_eq!(get_ldap_error(&error).unwrap().err.as_deref(), Some("no address resolved"));
}

#[test]
fn tls_wrap_rejects_names_that_are_no_server_names() {
    let error = tls_server_name("not a name").unwrap_err();
    assert!(error.to_string().contains("ldap: invalid TLS server name \"not a name\""), "{error}");
    // Rustls takes a root-dotted name as it is and checks that spelling.
    assert!(tls_server_name("localhost.").is_ok());
    assert!(tls_server_name("localhost").is_ok());
}

#[test]
fn message_ids_wrap_before_they_overflow() {
    let mut connection = Conn::default();
    assert_eq!(connection.next_id(), 1);
    connection.msg_id = i32::MAX - 2;
    assert_eq!(connection.next_id(), i32::MAX - 1);
    assert_eq!(connection.next_id(), 1, "back to the start, never zero or negative");
    assert_eq!(connection.next_id(), 2);
}

#[test]
fn ldap_errors_display_known_and_unassigned_result_codes() {
    let error = Error { result_code: 49, matched_dn: "dc=x".into(), err: Some("bad".into()) };
    assert_eq!(error.to_string(), "LDAP Result Code 49 \"Invalid Credentials\": bad");
    let error = Error { result_code: 999, ..Default::default() };
    assert_eq!(error.to_string(), "LDAP Result Code 999 \"\"");
}

#[test]
fn the_plain_dial_keeps_the_real_socket_plain_and_authenticates() {
    let directory = fake::Server::dir(standard_directory::standard());

    let mut connection = dial("tcp", &directory.addr()).unwrap();

    assert!(matches!(connection.stream, Some(ConnStream::Plain(_))), "a plain dial keeps a plain socket");
    assert!(!connection.is_tls);
    assert_eq!(connection.host, "127.0.0.1");
    connection.bind(standard_directory::SVC_DN, standard_directory::SVC_PW).unwrap();
    let error = connection.bind(standard_directory::ALICE, "wrong").unwrap_err();
    assert!(is_error_with_code(&error, LDAP_RESULT_INVALID_CREDENTIALS), "{error}");
    assert_eq!(
        directory.binds(),
        [
            (standard_directory::SVC_DN.to_string(), standard_directory::SVC_PW.to_string()),
            (standard_directory::ALICE.to_string(), "wrong".to_string()),
        ]
    );
}

#[test]
fn a_tls_dial_wraps_the_real_socket_with_the_trust_store_it_is_given() {
    let directory = fake::Server::dir_ldaps(standard_directory::standard());

    let mut connection = dial_tls("tcp", &directory.addr(), tls::client_config()).unwrap();

    assert!(matches!(connection.stream, Some(ConnStream::Tls(_))), "a TLS dial wraps the socket");
    assert!(connection.is_tls);
    assert_eq!(connection.host, "127.0.0.1");
    connection.bind(standard_directory::SVC_DN, standard_directory::SVC_PW).unwrap();
    assert_eq!(directory.binds(), [(standard_directory::SVC_DN.to_string(), standard_directory::SVC_PW.to_string())]);
}

#[test]
fn a_url_dial_without_a_trust_store_loads_the_system_one_and_refuses_the_test_certificate() {
    let directory = fake::Server::dir_ldaps(standard_directory::standard());

    let error = dial_url(&format!("ldaps://{}", directory.addr()), Vec::new()).unwrap_err();

    let message = error.to_string();
    assert!(is_error_with_code(&error, ERROR_NETWORK), "{message}");
    assert!(message.contains("ldap: TLS handshake failed"), "the socket is reached and the system store rejects the test CA: {message}");
}

#[test]
fn a_url_dial_with_a_deadline_reports_the_address_that_refused_the_connection() {
    let refused = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let deadline = DialOpt::Timeout(Duration::from_millis(500));

    let error = dial_url(&format!("ldap://127.0.0.1:{refused}"), vec![deadline]).unwrap_err();

    assert!(is_error_with_code(&error, LDAP_RESULT_CONNECT_ERROR), "{error}");
    assert!(error.to_string().contains("refused"), "{error}");
}

#[test]
fn a_url_dial_with_a_deadline_authenticates_over_a_real_socket() {
    let directory = fake::Server::dir(standard_directory::standard());

    let mut connection = dial_url(&directory.url(), vec![DialOpt::Timeout(Duration::from_secs(5))]).unwrap();

    assert!(matches!(connection.stream, Some(ConnStream::Plain(_))), "an ldap:// URL dials plain");
    assert_eq!(connection.host, "127.0.0.1");
    // The deadline of the dial does not become the timeout of the operations: the caller sets that one.
    assert_eq!(connection.timeout, Duration::ZERO);
    connection.bind(standard_directory::SVC_DN, standard_directory::SVC_PW).unwrap();
    assert_eq!(directory.binds(), [(standard_directory::SVC_DN.to_string(), standard_directory::SVC_PW.to_string())]);
}
