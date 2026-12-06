//! The kernel under the compatibility profile, in a process of its own: with the vendor name of the original server installed,
//! the derived prefixes, the ARN partition and the environment aliases are the original ones, byte for byte (the originals come
//! from `tests/fixtures/vendor_compat.txt`, no source holds them).
#[path = "../../../tests/vendor_fixture/mod.rs"]
mod vendor_fixture;
use s3lite_kernel::domain::kernel::arn;
use s3lite_kernel::domain::kernel::vendor_ident::{self, Ident};
use s3lite_kernel::pkg::{env, envname};
use vendor_fixture::{expect, install_compat};

fn guard() -> parking_lot::MutexGuard<'static, ()> {
    install_compat();
    let lock = env::lock_set_env();
    env::set_env_on();
    lock
}

fn clear(stem: &str) {
    // FIXME: Audit that the environment access only happens in single-threaded code.
    ["S3LITE_", "_S3LITE_"].iter().chain([expect("env_prefix")].iter()).for_each(|prefix| unsafe { std::env::remove_var(format!("{prefix}{stem}")) });
}

#[test]
fn the_derived_prefixes_are_the_recorded_originals() {
    let active = install_compat();
    assert_eq!(active.header_prefix(), expect("header_prefix"));
    assert_eq!(active.header_prefix_canonical(), expect("header_prefix_canonical"));
    assert_eq!(active.error_prefix(), expect("error_prefix"));
    assert_eq!(active.arn_prefix(), expect("arn_prefix"));
    assert_eq!(active.env_prefix(), expect("env_prefix"));
    assert_eq!(active.default_credential(), expect("default_credential"));
    assert_eq!(vendor_ident::error_code("BackendDown"), format!("{}BackendDown", expect("error_prefix")));
    assert_eq!(Ident::header("deployment-id").text(), format!("{}deployment-id", expect("header_prefix")));
}

#[test]
fn iam_role_arns_carry_the_partition_of_the_profile() {
    install_compat();
    let role = arn::new_iam_role_arn("backup", "us-east-1").unwrap();
    assert_eq!(role.string(), format!("{}iam:us-east-1::role/backup", expect("arn_prefix")));
    assert_eq!(arn::parse_text(&role.string()).unwrap(), role);
    assert!(arn::parse_text("arn:s3lite:iam:us-east-1::role/backup").is_err(), "the default partition is another vendor's");
}

#[test]
fn the_alias_of_the_vendor_is_read_and_the_primary_name_beats_it() {
    let _g = guard();
    clear("COMPAT_WIN");
    let alias = format!("{}COMPAT_WIN", expect("env_prefix"));
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var(&alias, "vendor") };
    assert_eq!(env::get_value("S3LITE_COMPAT_WIN", ""), "vendor", "the vendor spelling is read");
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("S3LITE_COMPAT_WIN", "primary") };
    assert_eq!(env::get_value("S3LITE_COMPAT_WIN", ""), "primary", "the primary name beats both");
    assert_eq!(env::get_value(&alias, ""), "primary", "an alias key resolves to the same variable");
    assert_eq!(envname::canonical(&alias), "S3LITE_COMPAT_WIN");
    clear("COMPAT_WIN");
}

#[test]
fn the_wire_name_and_the_notice_use_the_spelling_of_the_profile() {
    let _g = guard();
    clear("COMPAT_WIRE");
    let alias = format!("{}COMPAT_WIRE", expect("env_prefix"));
    assert_eq!(envname::wire_name("S3LITE_COMPAT_WIRE"), alias);
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var(&alias, "secret-value") };
    let text = envname::legacy_warning(&[]).expect("an alias of the profile is a legacy spelling in use");
    assert!(text.contains(&alias) && text.contains("S3LITE_COMPAT_WIRE"), "{text}");
    assert!(!text.contains("secret-value"), "{text}");
    clear("COMPAT_WIRE");
}
