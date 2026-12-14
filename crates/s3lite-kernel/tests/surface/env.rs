use s3lite_kernel::pkg::envname;
use s3lite_kernel::pkg::env::{get_value, list_all, lock_set_env, lookup_env};

#[test]
fn listing_configuration_reports_each_aliased_name_once() {
    const PRIMARY: &str = "S3LITE_KERNEL_TEST_ENDPOINTS_PRIMARY";
    const ALIAS: &str = "SILO_KERNEL_TEST_ENDPOINTS_PRIMARY";
    struct DropOverrides;
    impl Drop for DropOverrides {
        fn drop(&mut self) {
            envname::drop_override(PRIMARY);
            envname::drop_override(ALIAS);
        }
    }
    let _overrides = DropOverrides;
    envname::override_var(PRIMARY, Some("east"));
    envname::override_var(ALIAS, Some("west"));
    assert_eq!(list_all("SILO_KERNEL_TEST_ENDPOINTS_PRIMARY"), [PRIMARY]);
}

#[test]
fn a_malformed_remote_value_falls_back_to_the_declared_default() {
    const KEY: &str = "S3LITE_KERNEL_TEST_REMOTE_FALLBACK";
    struct DropOverride;
    impl Drop for DropOverride {
        fn drop(&mut self) {
            envname::drop_override(KEY);
        }
    }

    let _lock = lock_set_env();
    let _override = DropOverride;
    envname::override_var(KEY, Some("env://[::1"));
    assert!(lookup_env(KEY).unwrap_err().to_string().starts_with("parse"));
    assert_eq!(get_value(KEY, "fallback"), "fallback");
}
