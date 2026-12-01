use super::{envname, get_value, lock_set_env};

#[test]
fn a_whitespace_only_cleanup_interval_uses_the_configured_default() {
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

    assert_eq!(interval, "5m");
}
