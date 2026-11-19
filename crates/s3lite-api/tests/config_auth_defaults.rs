//! `s3lite-config` ranks before `s3lite-auth` and keeps a private copy of the default root credential; this test pins
//! the copy against the original, so the two can never drift apart.
use s3lite_api::internal::config as cfg;

#[test]
fn default_credentials_match_auth() {
    let default_credential_kvs = &cfg::DEFAULT_CREDENTIAL_KVS;
    assert_eq!(default_credential_kvs.get_value("access_key"), s3lite_api::internal::auth::DEFAULT_ACCESS_KEY);
    assert_eq!(default_credential_kvs.get_value("secret_key"), s3lite_api::internal::auth::DEFAULT_SECRET_KEY);
}
