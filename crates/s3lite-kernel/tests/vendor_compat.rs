//! The kernel under the compatibility profile, in a process of its own: with the vendor name of the original server installed,
//! the prefixes of PERSISTED names are the original ones, byte for byte (the originals come from
//! `tests/fixtures/vendor_compat.txt`, no source holds them), while error codes and environment variables stay the product's own.
#[path = "../../../tests/vendor_fixture/mod.rs"]
mod vendor_fixture;
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_kernel::domain::kernel::vendor_ident::Ident;
use s3lite_kernel::domain::kernel::{arn, errcode};
use s3lite_kernel::pkg::{env, envname};
use vendor_fixture::{expect, install_compat};

#[test]
fn the_derived_prefixes_are_the_recorded_originals() {
    let active = install_compat();
    assert_eq!(active.header_prefix(), expect("header_prefix"));
    assert_eq!(active.header_prefix_canonical(), expect("header_prefix_canonical"));
    assert_eq!(active.arn_prefix(), expect("arn_prefix"));
    assert_eq!(active.brand(), expect("brand"));
    assert_eq!(Ident::header("deployment-id").text(), format!("{}deployment-id", expect("header_prefix")));
}

#[test]
fn error_codes_are_the_products_own_under_the_profile() {
    install_compat();
    let code = errcode::error_code("BackendDown");
    assert_eq!(code, "XS3liteBackendDown");
    assert!(!code.starts_with(expect("error_prefix")), "{code}");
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
fn the_variables_of_the_vendor_are_not_read_under_the_profile() {
    install_compat();
    let _g = env::lock_set_env();
    env::set_env_on();
    let theirs = format!("{}COMPAT_IGNORED", expect("env_prefix"));
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var(&theirs, "vendor") };
    assert_eq!(env::get_value("S3LITE_COMPAT_IGNORED", "unset"), "unset", "the vendor spelling is not an alias");
    assert_eq!(envname::canonical(&theirs), theirs, "it is an unrelated variable");
    assert!(envname::legacy_warning(&[]).is_none_or(|text| !text.contains(&theirs)), "no notice is written about it");
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::remove_var(&theirs) };
}

#[test]
fn internal_metadata_keys_are_stored_with_the_prefix_of_the_profile_unless_another_is_set() {
    let active = install_compat();
    let unset = MetaPrefix::from_lookup(|_| None).unwrap();
    assert_eq!(unset.lower(), format!("{}internal-", expect("header_prefix")));
    assert_eq!(unset.canonical(), format!("{}Internal-", expect("header_prefix_canonical")));
    assert_eq!(unset, MetaPrefix::default());
    assert_eq!(unset, MetaPrefix::upstream_of(active));
    assert_eq!(MetaPrefix::from_lookup(|_| Some("s3lite".into())), Ok(MetaPrefix::S3lite), "an explicit setting still wins");
}
