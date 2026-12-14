//! A value that is only blanks: an empty setting means "not set", one of spaces is a value the caller gets trimmed.
use s3lite_kernel::pkg::env::{get_value, lock_set_env};
use s3lite_kernel::pkg::envname;

#[test]
fn an_empty_value_falls_back_and_a_blank_one_is_trimmed_to_nothing() {
    const KEY: &str = "S3LITE_SURFACE_BLANK_VALUE";

    let _lock = lock_set_env();
    envname::override_var(KEY, Some(""));
    let empty = get_value(KEY, "on");
    envname::override_var(KEY, Some(" \t"));
    let blank = get_value(KEY, "on");
    envname::drop_override(KEY);

    assert_eq!((empty.as_str(), blank.as_str()), ("on", ""));
}
