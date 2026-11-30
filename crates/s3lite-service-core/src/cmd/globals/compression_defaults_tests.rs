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

#[test]
fn standard_archive_suffixes_are_excluded_even_with_an_unspecified_content_type() {
    assert!(super::STANDARD_EXCLUDE_COMPRESS_EXTENSIONS.iter().any(|suffix| "records/export.zip".ends_with(suffix)));
    assert!(!super::STANDARD_EXCLUDE_COMPRESS_EXTENSIONS.iter().any(|suffix| "records/export.json".ends_with(suffix)));
}
