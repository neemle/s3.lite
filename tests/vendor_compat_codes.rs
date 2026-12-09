//! Error codes are on the wire, so the compatibility profile does not touch them: with the vendor name of the original server
//! installed (in a process of its own), the error tables hold the product's own codes and none of the original ones.
#[path = "vendor_fixture/mod.rs"]
mod vendor_fixture;
use s3lite_kernel::domain::kernel::errcode::{error_code, OWN_CODE_PREFIX};
use s3lite_types::reloc::api_errors::ERROR_CODES;
use s3lite_types::reloc::usage::{ERR_TIER_BACKEND_IN_USE, ERR_TIER_BACKEND_NOT_EMPTY, ERR_TIER_INVALID_CONFIG, ERR_TIER_MISSING_CREDENTIALS, ERR_TIER_TYPE_UNSUPPORTED};
use vendor_fixture::{expect, install_compat};

#[test]
fn the_error_tables_hold_the_products_codes_under_the_profile() {
    install_compat();
    assert_eq!(error_code("BackendDown"), format!("{OWN_CODE_PREFIX}BackendDown"));
    let theirs = expect("error_prefix");
    let mut own = 0;
    for error in ERROR_CODES.0.values() {
        assert!(!error.code.starts_with(theirs), "{}", error.code);
        own += usize::from(error.code.starts_with(OWN_CODE_PREFIX));
    }
    assert!(own > 0, "the table holds codes of the product");
    for error in [&*ERR_TIER_BACKEND_IN_USE, &*ERR_TIER_BACKEND_NOT_EMPTY, &*ERR_TIER_INVALID_CONFIG, &*ERR_TIER_MISSING_CREDENTIALS, &*ERR_TIER_TYPE_UNSUPPORTED] {
        assert!(error.code.starts_with(OWN_CODE_PREFIX), "{}", error.code);
    }
}
