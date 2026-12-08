//! Tests of [`super::vendor_ident`].
use super::vendor::{Vendor, active};
use super::vendor_ident::*;
use super::vendor_tests::{compat_expect, compat_fixture};

static LOWER: Ident = Ident::header("deployment-id");
static CANONICAL: Ident = Ident::header_canonical("Replication-Ready");
static META: Ident = Ident::amz_meta("Object-Perf");
static CODE: Ident = Ident::error_code("BackendDown");

#[test]
fn every_form_puts_the_vendor_name_where_the_original_has_it() {
    let default = Vendor::default();
    assert_eq!(LOWER.build(&default), "x-s3lite-deployment-id");
    assert_eq!(CANONICAL.build(&default), "X-S3lite-Replication-Ready");
    assert_eq!(META.build(&default), "X-Amz-Meta-S3lite-Object-Perf");
    assert_eq!(CODE.build(&default), "XS3liteBackendDown");
}

#[test]
fn an_ident_made_at_run_time_is_the_same_as_one_made_for_a_static() {
    let default = Vendor::default();
    let made = [Ident::header("a"), Ident::header_canonical("A"), Ident::amz_meta("A"), Ident::error_code("A")];
    let expected = ["x-s3lite-a", "X-S3lite-A", "X-Amz-Meta-S3lite-A", "XS3liteA"];
    for (ident, text) in made.iter().zip(expected) {
        assert_eq!(ident.build(&default), text);
    }
}

#[test]
fn the_compat_profile_builds_the_original_names() {
    let (compat, _) = compat_fixture();
    assert_eq!(LOWER.build(&compat), format!("{}deployment-id", compat_expect("header_prefix")));
    assert_eq!(CANONICAL.build(&compat), format!("{}Replication-Ready", compat_expect("header_prefix_canonical")));
    assert_eq!(META.build(&compat), format!("X-Amz-Meta-{}-Object-Perf", compat.title()));
    assert_eq!(CODE.build(&compat), format!("{}BackendDown", compat_expect("error_prefix")));
}

#[test]
fn the_global_text_is_built_once_from_the_active_profile() {
    assert_eq!(LOWER.get(), "x-s3lite-deployment-id");
    assert!(std::ptr::eq(LOWER.get(), LOWER.text()));
    assert_eq!(LOWER.to_string(), LOWER.get());
    assert_eq!(format!("{CODE:?}"), "Ident(\"XS3liteBackendDown\")");
    assert_eq!(META.get(), META.build(active()));
}

#[test]
fn error_codes_are_built_and_taken_apart_by_profile() {
    let default = Vendor::default();
    assert_eq!(default.error_code("InvalidObjectName"), "XS3liteInvalidObjectName");
    assert_eq!(error_code("InvalidObjectName"), "XS3liteInvalidObjectName");
    assert_eq!(default.strip_error_prefix("XS3liteBackendDown"), Some("BackendDown"));
    assert_eq!(default.strip_error_prefix("BackendDown"), None);
    let (compat, _) = compat_fixture();
    let original = compat.error_code("BackendDown");
    assert_eq!(original, format!("{}BackendDown", compat_expect("error_prefix")));
    assert_eq!(compat.strip_error_prefix(&original), Some("BackendDown"));
    assert_eq!(default.strip_error_prefix(&original), None);
}

#[test]
fn the_name_forms_put_the_vendor_name_where_the_original_has_it() {
    let default = Vendor::default();
    let made = [Ident::name("_node"), Ident::path("/health"), Ident::title("Env"), Ident::brand("UsersSys"), Ident::upper("_X")];
    let expected = ["s3lite_node", "/s3lite/health", "S3liteEnv", "S3liteUsersSys", "S3LITE_X"];
    for (ident, text) in made.iter().zip(expected) {
        assert_eq!(ident.build(&default), text);
    }
}

#[test]
fn the_identifiers_of_this_crate_follow_the_vendor_profile() {
    let (compat, _) = compat_fixture();
    let table: [(&str, &Ident); 3] = [
        ("SYS_RESERVED_BUCKET", &crate::domain::kernel::objnames::SYS_RESERVED_BUCKET),
        ("SYS_RESERVED_BUCKET_PATH", &crate::domain::kernel::objnames::SYS_RESERVED_BUCKET_PATH),
        ("JWT_KEY_ID", &crate::pkg::env::JWT_KEY_ID),
    ];
    for (name, ident) in table {
        assert_eq!(ident.build(&compat), compat_expect(&format!("ident.kernel.{name}")), "{name}");
    }
}
