use super::STANDARD_EXCLUDE_COMPRESS_CONTENT_TYPES;
use s3lite_kernel::domain::kernel::wildcard::match_simple;

#[test]
fn already_compressed_content_is_excluded_by_its_mime_type_without_a_file_extension() {
    let content_type = "application/x-compress";
    assert!(
        STANDARD_EXCLUDE_COMPRESS_CONTENT_TYPES.iter().any(|pattern| match_simple(pattern, content_type)),
        "default compression exclusions must match an ordinary {content_type} header"
    );
}
