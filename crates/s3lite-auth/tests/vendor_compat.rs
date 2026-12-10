//! The default root credential under the compatibility profile, in a process of its own: the profile selects the names of
//! stored data only, so user and password are the product's own.
#[path = "../../../tests/vendor_fixture/mod.rs"]
mod vendor_fixture;
use s3lite_auth::auth::{default_access_key, default_credentials, default_secret_key};
use vendor_fixture::install_compat;

#[test]
fn the_default_credentials_are_the_products_own_under_the_profile() {
    install_compat();
    let credentials = default_credentials();
    assert_eq!((credentials.access_key.as_str(), credentials.secret_key.as_str()), ("s3liteadmin", "s3liteadmin"));
    assert_eq!((default_access_key(), default_secret_key()), ("s3liteadmin", "s3liteadmin"));
}
