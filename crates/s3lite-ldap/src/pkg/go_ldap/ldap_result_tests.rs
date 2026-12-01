use super::{ERROR_UNEXPECTED_RESPONSE, Elem, LDAPResult};
use crate::pkg::go_ldap::constants_application::{TAG_ENUMERATED, TAG_OCTET_STRING};
use crate::pkg::go_ldap::constants_scope::APPLICATION_BIND_RESPONSE;
use crate::pkg::go_ldap::{LDAP_RESULT_INVALID_CREDENTIALS, is_error_with_code};
use s3lite_testkit::ldap_server::ber;

fn decode_result_code(code: i64) -> anyhow::Result<LDAPResult> {
    let fields = ber::cat(&[
        ber::int(TAG_ENUMERATED, code),
        ber::oct(TAG_OCTET_STRING, b""),
        ber::oct(TAG_OCTET_STRING, b""),
    ]);
    LDAPResult::parse(&Elem { tag: APPLICATION_BIND_RESPONSE, content: &fields })
}

#[test]
fn ldap_rejects_a_result_code_outside_the_u16_range() {
    for code in [65536, 65537, -1] {
        let error = decode_result_code(code).map(|result| result.code).unwrap_err();
        assert!(is_error_with_code(&error, ERROR_UNEXPECTED_RESPONSE), "{code}: {error}");
    }
}

#[test]
fn ldap_preserves_the_invalid_credentials_result_code() {
    let result = decode_result_code(i64::from(LDAP_RESULT_INVALID_CREDENTIALS)).unwrap();
    let error = result.check().unwrap_err();
    assert!(is_error_with_code(&error, LDAP_RESULT_INVALID_CREDENTIALS), "{error}");
    assert!(error.to_string().contains("Invalid Credentials"));
}
