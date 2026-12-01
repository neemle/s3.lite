use super::*;
use s3lite_kernel::pkg::envname::{drop_override, override_var};

#[test]
fn storage_class_configuration_accepts_a_larger_inline_block_after_logging_the_advisory() {
    let name = "S3LITE_STORAGE_CLASS_INLINE_BLOCK";
    let _restore = scopeguard::guard(name, drop_override);
    override_var(name, Some("256KiB"));
    install_hooks();

    let settings = storageclass::lookup_config(&storageclass::DEFAULT_KVS, 4).unwrap();
    assert_eq!(settings.inline_block(), 256 * 1024);
}
