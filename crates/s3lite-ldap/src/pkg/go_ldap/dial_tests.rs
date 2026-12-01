use super::tls_dial::{connect_any, split_url, tls_server_name};
use super::{Conn, LDAP_RESULT_CONNECT_ERROR, LDAPResult, compile_filter, get_ldap_error};
use s3lite_testkit::ldap_server::ber::hex;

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
fn filter_assertions_accept_the_utf8_replacement_character() {
    let expected = compile_filter(r"(displayName=Marie\ef\bf\bd)").unwrap();

    let actual = compile_filter("(displayName=Marie\u{fffd})").unwrap();

    assert_eq!(actual, expected);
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
fn ldap_results_display_code_and_message() {
    let result = LDAPResult { code: 49, matched_dn: "dc=x".into(), message: "bad".into(), referrals: vec![] };
    assert_eq!(result.to_string(), "LDAP Result Code 49 \"Invalid Credentials\": bad");
    let result = LDAPResult { code: 999, matched_dn: String::new(), message: String::new(), referrals: vec![] };
    assert_eq!(result.to_string(), "LDAP Result Code 999 \"\": ");
}
