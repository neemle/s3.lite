//! `s3lite-config` ranks before `s3lite-auth` and keeps a private copy of the default root credential; this test pins
//! the copy against the original, so the two can never drift apart.
use s3lite_api::internal::config as cfg;

#[test]
fn default_credentials_match_auth() {
    let c = &cfg::DefaultCredentialKVS;
    assert_eq!(c.Get("access_key"), s3lite_api::internal::auth::DefaultAccessKey);
    assert_eq!(c.Get("secret_key"), s3lite_api::internal::auth::DefaultSecretKey);
}
