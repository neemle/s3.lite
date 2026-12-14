//! Tests of [`s3lite_kernel::domain::kernel::vendor_ident`].
use s3lite_kernel::domain::kernel::vendor::{Vendor, active};
use s3lite_kernel::domain::kernel::vendor_ident::{Ident, brand};
use crate::vendor_tests::{compat_expect, compat_fixture};

static HEADER: Ident = Ident::header("multipart-checksum");
static NAME: Ident = Ident::name("-redis-1");
static TITLE: Ident = Ident::title("Env");
static BRAND: Ident = Ident::brand("");

#[test]
fn every_form_puts_the_vendor_name_where_the_stored_format_has_it() {
    let default = Vendor::default();
    let made = [&HEADER, &NAME, &TITLE, &BRAND].map(|ident| ident.build(&default));
    assert_eq!(made, ["x-s3lite-multipart-checksum", "s3lite-redis-1", "S3liteEnv", "S3lite"]);
}

#[test]
fn a_name_made_while_running_is_the_same_as_a_static_one() {
    let default = Vendor::default();
    let made = [Ident::header("multipart-checksum"), Ident::name("-redis-1"), Ident::title("Env"), Ident::brand("")];
    assert_eq!(made.map(|ident| ident.build(&default)), [&HEADER, &NAME, &TITLE, &BRAND].map(|ident| ident.build(&default)));
}

#[test]
fn the_compat_profile_builds_the_original_names() {
    let (compat, _) = compat_fixture();
    assert_eq!(HEADER.build(&compat), format!("{}multipart-checksum", compat_expect("header_prefix")));
    assert_eq!(NAME.build(&compat), format!("{}-redis-1", compat.name()));
    assert_eq!(TITLE.build(&compat), format!("{}Env", compat.title()));
    assert_eq!(BRAND.build(&compat), compat_expect("brand"));
}

#[test]
fn the_global_text_is_built_once_from_the_active_profile() {
    assert_eq!(HEADER.get(), "x-s3lite-multipart-checksum");
    assert!(std::ptr::eq(HEADER.get(), HEADER.get()));
    assert_eq!(HEADER.to_string(), HEADER.text());
    assert_eq!(format!("{NAME:?}"), "Ident(\"s3lite-redis-1\")");
    assert_eq!(TITLE.text(), TITLE.build(active()));
}
