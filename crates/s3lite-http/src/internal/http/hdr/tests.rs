use super::*;

#[test]
fn names_match_without_case_and_values_keep_their_bytes() {
    let mut headers = HeaderMap::new();
    set(&mut headers, "X-Amz-Meta-Key", "caf\u{e9}");
    add(&mut headers, "x-amz-meta-key", "two");
    headers.append("x-amz-meta-raw", HeaderValue::from_bytes(&[0x61, 0xff]).unwrap());
    assert_eq!(get(&headers, "X-AMZ-META-KEY"), "caf\u{e9}");
    assert_eq!(values(&headers, "x-amz-meta-key"), ["caf\u{e9}", "two"]);
    let raw = get(&headers, "X-Amz-Meta-Raw");
    assert_eq!(&*go_string_to_bytes(&raw), &[0x61, 0xff]);
    assert_eq!(get(&headers, "absent"), "");
}

#[test]
fn set_replaces_and_a_bad_name_is_left_out() {
    let mut headers = HeaderMap::new();
    add(&mut headers, "ETag", "a");
    set(&mut headers, "etag", "b");
    set(&mut headers, "bad name", "x");
    assert_eq!(values(&headers, "ETag"), ["b"]);
    assert_eq!(headers.len(), 1);
}

#[test]
fn canonical_key_is_the_go_spelling() {
    assert_eq!(canonical_key("x-amz-META-key"), "X-Amz-Meta-Key");
    assert_eq!(canonical_key("with space"), "with space");
}
