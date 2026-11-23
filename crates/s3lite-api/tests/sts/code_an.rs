use s3lite_api::cmd::*;
use axum::body::Body;
use s3lite_api::cmd::rest_kit::routes::RouteReq;
use s3lite_api::cmd::rest_kit::{AdminCall, AdminErr, RestReq, is_form_content_type, sts_form_values};
use s3lite_time::Timestamp;
use std::time::Duration;
use tower::ServiceExt;
use crate::constants::FORM;
use crate::iam_form::{fresh_iam, head};

#[test]
fn every_sts_error_code_has_its_status_and_wire_code() {
    for (code, status, wire) in [
        (ERR_STS_ACCESS_DENIED, 403, "AccessDenied"),
        (ERR_STS_MISSING_PARAMETER, 400, "MissingParameter"),
        (ERR_STS_INVALID_PARAMETER_VALUE, 400, "InvalidParameterValue"),
        (ERR_STS_WEB_IDENTITY_EXPIRED_TOKEN, 400, "ExpiredToken"),
        (ERR_STS_CLIENT_GRANTS_EXPIRED_TOKEN, 400, "ExpiredToken"),
        (ERR_STS_INVALID_CLIENT_GRANTS_TOKEN, 400, "InvalidClientGrantsToken"),
        (ERR_STS_MALFORMED_POLICY_DOCUMENT, 400, "MalformedPolicyDocument"),
        (ERR_STS_INSECURE_CONNECTION, 400, "InsecureConnection"),
        (ERR_STS_INVALID_CLIENT_CERTIFICATE, 400, "InvalidClientCertificate"),
        (ERR_STS_TOO_MANY_INTERMEDIATE_C_AS, 400, "TooManyIntermediateCAs"),
        (ERR_STS_NOT_INITIALIZED, 503, "STSNotInitialized"),
        (ERR_STSIAM_NOT_INITIALIZED, 503, "STSIAMNotInitialized"),
        (ERR_STS_UPSTREAM_ERROR, 500, "InternalError"),
        (ERR_STS_INTERNAL_ERROR, 500, "InternalError"),
    ] {
        let (got, body) = sts_error_body("REQ1", code, None);
        let body = String::from_utf8(body).unwrap();
        assert_eq!(got, status, "{wire}");
        assert!(body.contains(&format!("<Code>{wire}</Code>")) && body.contains("<RequestId>REQ1</RequestId>"), "{body}");
    }
    let (_, body) = sts_error_body("R", ERR_STS_INVALID_PARAMETER_VALUE, Some(&anyhow::anyhow!("own message")));
    assert!(String::from_utf8(body).unwrap().contains("<Message>own message</Message>"), "the message of the error wins");
    let (status, _) = sts_error_body("R", 999, None);
    assert_eq!(status, 500, "an unknown code is an internal error");
    assert!(String::from_utf8(sts_throttled_body("R9")).unwrap().contains("<RequestId>R9</RequestId>"));
}

#[test]
fn authentication_errors_become_sts_errors() {
    for denied in [ERR_SIGNATURE_DOES_NOT_MATCH, ERR_INVALID_ACCESS_KEY_ID, ERR_ACCESS_KEY_DISABLED, ERR_ACCESS_DENIED, ERR_INVALID_DIGEST] {
        assert_eq!(api_to_sts_error(denied), ERR_STS_ACCESS_DENIED, "{denied:?}");
    }
    assert_eq!(api_to_sts_error(ERR_SERVER_NOT_INITIALIZED), ERR_STS_NOT_INITIALIZED);
    assert_eq!(api_to_sts_error(ERR_INTERNAL_ERROR), ERR_STS_INTERNAL_ERROR);
}

#[test]
fn the_parent_user_of_an_openid_login_is_a_file_name_safe_hash_of_subject_and_issuer() {
    let parent = openid_parent_user("alice", "https://idp.example.com/realms/main");
    assert_eq!(parent, "WjMswun6vwqB2F5SOkxiLq-MPwpGiz9p4njNfjXxnWM");
    assert!(parent.len() == 43 && parent.chars().all(|character| character.is_ascii_alphanumeric() || character == '-' || character == '_'), "{parent}");
    assert_eq!(openid_parent_user("", ""), "l7o2S116VAURh_srgrAmF79Ntp0xvJEF_Hy7bwpdctY");
    assert_ne!(openid_parent_user("alice", "a"), openid_parent_user("alice", "b"), "the issuer is part of the identity");
}

#[test]
fn an_expired_token_has_the_code_of_the_api_that_got_it() {
    let expired = s3lite_api::internal::config::identity::openid::err_token_expired();
    assert_eq!(sso_token_err_code(&expired, "AssumeRoleWithClientGrants"), ERR_STS_CLIENT_GRANTS_EXPIRED_TOKEN);
    assert_eq!(sso_token_err_code(&expired, "AssumeRoleWithWebIdentity"), ERR_STS_WEB_IDENTITY_EXPIRED_TOKEN);
    assert_eq!(sso_token_err_code(&anyhow::anyhow!("bad signature"), "AssumeRoleWithWebIdentity"), ERR_STS_INVALID_PARAMETER_VALUE);
}

#[test]
fn credentials_do_not_out_live_their_certificate() {
    let now = Timestamp::now();
    let hour = chrono::Duration::hours(1);
    assert_eq!(cert_expiry(hour, Timestamp(*now + chrono::Duration::days(30)), now), hour, "the configured expiry when the certificate lasts longer");
    let short = cert_expiry(hour, Timestamp(*now + chrono::Duration::minutes(5)), now);
    assert_eq!(short, chrono::Duration::minutes(5), "the time until the certificate expires");
    assert!(cert_expiry(hour, Timestamp(*now - chrono::Duration::minutes(5)), now) < chrono::Duration::zero(), "an expired certificate gives an expired credential");
}

#[test]
fn a_custom_token_login_lasts_the_shorter_of_the_request_and_the_plugin() {
    assert_eq!(custom_token_expiry(None, 3600), 3600);
    assert_eq!(custom_token_expiry(Some(600), 3600), 600);
    assert_eq!(custom_token_expiry(Some(7200), 3600), 3600);
}

#[test]
fn the_source_of_an_ldap_login_is_the_peer_unless_a_trusted_proxy_forwards_it() {
    assert_eq!(get_stsldap_login_peer_addr("10.0.0.7:5555"), "10.0.0.7");
    assert_eq!(get_stsldap_login_peer_addr("garbage"), "garbage");
    assert_eq!(get_stsldap_login_canonical_ip("[::ffff:10.0.0.7]:80"), "10.0.0.7");
    assert_eq!(get_stsldap_login_canonical_ip("2001:db8::1"), "2001:db8::1");
    assert_eq!(get_stsldap_login_canonical_ip("not an ip"), "");

    let state = fresh_iam();
    let mut rest_req = RestReq::new(head("POST", "/", Some(FORM), None).header("x-real-ip", "203.0.113.9").body(Body::empty()).unwrap());
    rest_req.remote = "10.0.0.7:5555".to_string();
    assert_eq!(get_stsldap_login_source_ip(&state.iam, &rest_req), "10.0.0.7", "a header of a peer that is no trusted proxy is ignored");
    assert_eq!(get_stsldap_trusted_proxy_source_ip(&state.iam, &rest_req), "203.0.113.9", "the real IP the proxy sets");
    let rest_req = RestReq::new(head("POST", "/", None, None).header("x-forwarded-for", "198.51.100.1, 10.9.9.9, 203.0.113.9").body(Body::empty()).unwrap());
    assert_eq!(get_stsldap_trusted_proxy_source_ip(&state.iam, &rest_req), "203.0.113.9", "the chain is walked from the right");
    let rest_req = RestReq::new(head("POST", "/", None, None).body(Body::empty()).unwrap());
    assert_eq!(get_stsldap_login_source_ip(&state.iam, &rest_req), "", "no peer, no source");
}

#[test]
fn the_ldap_limiter_throttles_one_source_and_refunds_what_does_not_count() {
    let limiter = new_stsldap_login_rate_limiter(Duration::from_secs(3600), 2, Duration::from_secs(60));
    let mut first = limiter.reserve("192.0.2.1").expect("first attempt");
    let _second = limiter.reserve("192.0.2.1").expect("second attempt");
    assert!(limiter.reserve("192.0.2.1").is_none(), "the burst of the source is used");
    assert!(limiter.reserve("192.0.2.2").is_some(), "another source has its own bucket");
    assert!(limiter.reserve("").is_some(), "an unknown source is not throttled");
    first.cancel();
    assert!(limiter.reserve("192.0.2.1").is_some(), "a cancelled attempt is given back");
}
