use s3lite_kernel::domain::kernel::headerkey::canonical_mime_key;

#[test]
fn canonicalises_like_the_reference() {
    assert_eq!(canonical_mime_key("x-amz-date"), "X-Amz-Date");
    assert_eq!(canonical_mime_key("CONTENT-type"), "Content-Type");
    assert_eq!(canonical_mime_key("etag"), "Etag");
    assert_eq!(canonical_mime_key(""), "");
}

#[test]
fn a_key_with_a_non_token_byte_is_left_alone() {
    assert_eq!(canonical_mime_key("bad key"), "bad key");
    assert_eq!(canonical_mime_key("x-é"), "x-é");
}
