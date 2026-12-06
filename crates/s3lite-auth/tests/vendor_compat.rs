//! The default root credential under the compatibility profile, in a process of its own: with the vendor name of the original
//! server installed, user and password are the original ones (recorded in `tests/fixtures/vendor_compat.txt`).
#[path = "../../../tests/vendor_fixture/mod.rs"]
mod vendor_fixture;
use s3lite_auth::auth::{default_access_key, default_credentials, default_secret_key};
use vendor_fixture::{expect, install_compat};

#[test]
fn the_default_credentials_are_the_recorded_originals() {
    install_compat();
    let credentials = default_credentials();
    assert_eq!(credentials.access_key, expect("default_credential"));
    assert_eq!(credentials.secret_key, expect("default_credential"));
    assert_eq!(default_access_key(), expect("default_credential"));
    assert_eq!(default_secret_key(), expect("default_credential"));
}
