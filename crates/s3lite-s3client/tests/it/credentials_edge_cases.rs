//! Credential provider corners: expiry bookkeeping and endpoint shapes without ports.
use crate::fake::{Fake, Resp};
use s3lite_s3client::credentials::*;

fn sts_body(root: &str) -> String {
    format!(
        "<{0}Response><{0}Result><Credentials><AccessKeyId>A</AccessKeyId><SecretAccessKey>S</SecretAccessKey><SessionToken>T</SessionToken><Expiration>2099-01-01T00:00:00Z</Expiration></Credentials></{0}Result></{0}Response>",
        root
    )
}

#[test]
fn providers_that_never_fetched_credentials_are_expired() {
    assert!(STSWebIdentity::default().IsExpired());
    assert!(STSClientGrants::default().IsExpired());
    assert!(LDAPIdentity::default().IsExpired());
    assert!(STSAssumeRole::default().IsExpired());
    assert!(IAM::<()>::default().IsExpired());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn providers_stay_valid_after_a_successful_retrieval() {
    let fake = Fake::start(|_| Resp::xml(200, &sts_body("AssumeRole"))).await;
    let endpoint = format!("http://{}", fake.host());
    let ldap = LDAPIdentity { STSEndpoint: endpoint.clone(), LDAPUsername: "u".into(), LDAPPassword: "p".into(), ..Default::default() };
    assert_eq!(ldap.Retrieve().unwrap().AccessKeyID, "A");
    assert!(!ldap.IsExpired());
    let grants = STSClientGrants { STSEndpoint: endpoint.clone(), GetClientGrantsTokenExpiry: Some(Box::new(|| Ok(ClientGrantsToken { Token: "t".into(), Expiry: 600 }))), ..Default::default() };
    grants.Retrieve().unwrap();
    assert!(!grants.IsExpired());
    assert_eq!(fake.last().q("DurationSeconds"), Some("600"));
    let web = STSWebIdentity { STSEndpoint: endpoint, GetWebIDTokenExpiry: Some(Box::new(|| Ok(WebIdentityToken { Token: "t".into(), ..Default::default() }))), ..Default::default() };
    web.Retrieve().unwrap();
    assert!(!web.IsExpired());
}

#[test]
fn endpoints_without_a_port_or_host_are_signed_and_then_fail_to_connect() {
    let opts = || STSAssumeRoleOptions { AccessKey: "AK".into(), SecretKey: "SK".into(), ..Default::default() };
    // host without a port: the signed host is the bare name
    assert!(NewSTSAssumeRole("http://s3lite-test.invalid/", opts()).unwrap().Get().is_err());
    // no host at all
    assert!(NewSTSAssumeRole("file:///nowhere", opts()).unwrap().Get().is_err());
}
