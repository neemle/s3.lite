use s3lite_kernel::domain::kernel::errcode::{error_code, strip_error_prefix};

#[test]
fn a_code_is_the_prefix_and_the_name() {
    assert_eq!(error_code("BackendDown"), "XS3liteBackendDown");
    assert_eq!(strip_error_prefix("XS3liteBackendDown"), Some("BackendDown"));
    assert_eq!(strip_error_prefix("BackendDown"), None);
}
