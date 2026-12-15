use s3lite_kernel::domain::kernel::objnames::{SLASH_SEPARATOR, SLASH_SEPARATOR_CHAR, SYS_RESERVED_BUCKET, SYS_RESERVED_BUCKET_PATH, decode_dir_object, encode_dir_object, has_bad_path_component, has_suffix, is_dir_object, is_max_part_id, is_valid_object_name, is_valid_object_prefix};

#[test]
fn reserved_path_is_slash_plus_bucket() {
    assert_eq!(SYS_RESERVED_BUCKET_PATH, format!("{}{}", SLASH_SEPARATOR, SYS_RESERVED_BUCKET));
    assert_eq!(SLASH_SEPARATOR_CHAR, SLASH_SEPARATOR.as_bytes()[0]);
}

#[test]
fn dir_object_round_trip() {
    assert_eq!(encode_dir_object("a/b/"), "a/b__XLDIR__");
    assert_eq!(encode_dir_object("a/b"), "a/b");
    assert_eq!(decode_dir_object("a/b__XLDIR__"), "a/b/");
    assert_eq!(decode_dir_object("a/b"), "a/b");
    assert!(is_dir_object("a/b/"));
    assert!(is_dir_object("a/b__XLDIR__"));
    assert!(!is_dir_object("a/b"));
}

#[test]
fn has_suffix_is_case_sensitive() {
    assert!(has_suffix("abc", "bc"));
    assert!(!has_suffix("abC", "bc"));
}

#[test]
fn object_name_validity() {
    assert!(is_valid_object_name("a/b"));
    assert!(!is_valid_object_name(""));
    assert!(!is_valid_object_name("a/b/"), "trailing slash is not an object name");
    assert!(is_valid_object_prefix("a/b/"));
    assert!(is_valid_object_prefix(""));
    assert!(!is_valid_object_prefix("a//b"));
    assert!(!is_valid_object_prefix("a/../b"));
    assert!(!is_valid_object_prefix("a\0b"));
}

#[test]
fn bad_path_components() {
    assert!(has_bad_path_component(".."));
    assert!(has_bad_path_component("a/./b"));
    assert!(has_bad_path_component(r"a\..\b"));
    assert!(has_bad_path_component("a/ .. /b"));
    assert!(!has_bad_path_component("a/..b/c"));
    assert!(!has_bad_path_component("/a/b"));
    assert!(has_bad_path_component(&"a".repeat(33 << 10)));
}

#[test]
fn part_id() {
    assert!(!is_max_part_id(10000));
    assert!(is_max_part_id(10001));
}
