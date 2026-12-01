use super::*;

#[test]
fn inline_threshold_must_fit_in_signed_bytes() {
    let mut settings = config::KVS::default();
    settings.set(INLINE_BLOCK, "8 EiB");
    let error = lookup_config(&settings, 8).unwrap_err().to_string();
    assert!(error.contains("inline_block") && error.contains("8 EiB"), "{error}");

    settings.set(INLINE_BLOCK, "64 KiB");
    let loaded = lookup_config(&settings, 8).unwrap();
    assert_eq!(loaded.inline_block(), 64 * 1024);
    assert!(loaded.should_inline(64 * 1024, false));
}
