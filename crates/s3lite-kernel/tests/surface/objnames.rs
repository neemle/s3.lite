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
}

/// retainSlash - retains slash from a path.
pub fn retain_slash(text: &str) -> String {
if text == "" {
    return text.to_string();
}
format!("{}{}", text.strip_suffix(SLASH_SEPARATOR).unwrap_or(text), SLASH_SEPARATOR)
}

/// path2BucketObjectWithBasePath returns bucket and prefix, if any, of a 'path'. basePath is trimmed from the front of
/// the 'path'.
pub fn path2_bucket_object_with_base_path(base_path: &str, path: &str) -> (String, String) {
let path = path.strip_prefix(base_path).unwrap_or(path);
let path = path.strip_prefix(SLASH_SEPARATOR).unwrap_or(path);
let separator_position = path.find(SLASH_SEPARATOR);
match separator_position {
    None => (path.to_string(), String::new()),
    Some(separator_position) => (path[..separator_position].to_string(), path[separator_position + SLASH_SEPARATOR.len()..].to_string()),
}
}

/// path2BucketObject returns bucket and prefix, if any, of a 'path'.
pub fn path2_bucket_object(text: &str) -> (String, String) {
path2_bucket_object_with_base_path("", text)
}

/// pathClean is like path.Clean but does not return "." for empty inputs, instead returns "empty" as is.
pub fn path_clean(path: &str) -> String {
let cp = s3lite_kernel::domain::kernel::pathx::clean(path);
if cp == "." {
    return String::new();
}
cp
