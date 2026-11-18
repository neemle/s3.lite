//! Credential provider corners: expiry bookkeeping and endpoint shapes without ports.
use crate::fake::{Fake, Resp};
use s3lite_s3client::credentials::*;

fn sts_body(root: &str) -> String {
    format!(
        "<{root}Response><{root}Result><Credentials><AccessKeyId>A</AccessKeyId><SecretAccessKey>S</SecretAccessKey><SessionToken>T</SessionToken><Expiration>2099-01-01T00:00:00Z</Expiration></Credentials></{root}Result></{root}Response>"
    )
}

#[test]
fn providers_that_never_fetched_credentials_are_expired() {
    assert!(STSWebIdentity::default().is_expired());
    assert!(STSClientGrants::default().is_expired());
    assert!(LDAPIdentity::default().is_expired());
    assert!(STSAssumeRole::default().is_expired());
    assert!(IAM::<()>::default().is_expired());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn providers_stay_valid_after_a_successful_retrieval() {
    let fake = Fake::start(|_| Resp::xml(200, &sts_body("AssumeRole"))).await;
    let endpoint = format!("http://{}", fake.host());
    let ldap = LDAPIdentity { sts_endpoint: endpoint.clone(), ldap_username: "u".into(), ldap_password: "p".into(), ..Default::default() };
    assert_eq!(ldap.retrieve().unwrap().access_key_id, "A");
    assert!(!ldap.is_expired());
    let grants = STSClientGrants { sts_endpoint: endpoint.clone(), get_client_grants_token_expiry: Some(Box::new(|| Ok(ClientGrantsToken { token: "t".into(), expiry: 600 }))), ..Default::default() };
    grants.retrieve().unwrap();
    assert!(!grants.is_expired());
    assert_eq!(fake.last().q("DurationSeconds"), Some("600"));
    let web = STSWebIdentity { sts_endpoint: endpoint, get_web_id_token_expiry: Some(Box::new(|| Ok(WebIdentityToken { token: "t".into(), ..Default::default() }))), ..Default::default() };
    web.retrieve().unwrap();
    assert!(!web.is_expired());
}

#[test]
fn endpoints_without_a_port_or_host_are_signed_and_then_fail_to_connect() {
    let options = || STSAssumeRoleOptions { access_key: "AK".into(), secret_key: "SK".into(), ..Default::default() };
    // host without a port: the signed host is the bare name
    assert!(new_sts_assume_role("http://s3lite-test.invalid/", options()).unwrap().get_value().is_err());
    // no host at all
    assert!(new_sts_assume_role("file:///nowhere", options()).unwrap().get_value().is_err());
}
