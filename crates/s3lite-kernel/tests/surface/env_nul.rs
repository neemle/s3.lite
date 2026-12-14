use s3lite_kernel::pkg::env::{envname, lookup_env_with};
use std::ffi::{OsStr, OsString};

const KEY: &str = "S3LITE_NOTIFY_WEBHOOK_AUTH_TOKEN_NUL_REGRESSION";

struct Override;

impl Drop for Override {
    fn drop(&mut self) {
        envname::drop_override(KEY);
    }
}

#[test]
fn a_remote_value_with_a_nul_byte_cannot_overwrite_the_last_usable_value() {
    let _override = Override;
    envname::override_var(KEY, Some("env+tls://user:password@config.example/variables"));

    let fetch = |_: &str, _: &str| Ok(("partial\0value".into(), "user".into(), "password".into()));
    let mut write = |_: &str, _: &OsStr| panic!("a value with a NUL cannot be written to the process environment");
    let with_cache = lookup_env_with(
        KEY,
        &fetch,
        &|name| {
            assert_eq!(name, format!("_{KEY}"));
            Some(OsString::from("last-usable-value"))
        },
        &mut write,
    )
    .unwrap();
    assert_eq!(with_cache, ("last-usable-value".into(), String::new(), String::new()));

    let error = lookup_env_with(KEY, &fetch, &|_| None, &mut write).unwrap_err();
    assert_eq!(error.to_string(), "environment value contains a NUL byte");
}
