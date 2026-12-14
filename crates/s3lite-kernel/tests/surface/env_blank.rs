use s3lite_kernel::pkg::envname;
use s3lite_kernel::pkg::env::{get_value, lock_set_env};

#[test]
fn whitespace_only_root_access_does_not_enable_root_access() {
    const KEY: &str = "S3LITE_API_ROOT_ACCESS";

    let _lock = lock_set_env();
    let spellings = envname::spellings(KEY);
    for name in &spellings {
        envname::override_var(name, None);
    }
    let unset = get_value(KEY, "on");
    envname::override_var(KEY, Some(""));
    let empty = get_value(KEY, "on");
    envname::override_var(KEY, Some(" \t"));
    let whitespace_only = get_value(KEY, "on");
    for name in &spellings {
        envname::drop_override(name);
    }

    assert_eq!(unset, "on");
    assert_eq!(empty, "on");
    assert_eq!(whitespace_only, "");
}

#[test]
fn a_whitespace_only_cleanup_interval_leaves_the_legacy_lookup_to_the_caller() {
    const KEY: &str = "S3LITE_API_DELETE_CLEANUP_INTERVAL";

    let _lock = lock_set_env();
    let spellings = envname::spellings(KEY);
    for name in &spellings {
        envname::override_var(name, Some(" \t"));
    }
    let interval = get_value(KEY, "5m");
    for name in &spellings {
        envname::drop_override(name);
    }

    assert_eq!(interval, "");
}
