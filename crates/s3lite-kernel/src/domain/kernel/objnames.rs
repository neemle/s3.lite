//! Object-name and reserved-path constants shared by the storage layout and the inter-node REST routes.
//!
//! They are part of the frozen on-wire / on-disk vocabulary (REST route prefixes are built from them), so the values
//! must never change; the reserved bucket follows the vendor name of the deployment. They live in the kernel so that the vocabulary crates below the service layer (for example
//! `s3lite-rpc-proto`) can use them without depending on the root crate's handler files.
#![warn(unused_must_use)]

/// SlashSeparator - slash separator.
pub const SLASH_SEPARATOR: &str = "/";

/// SlashSeparatorChar - slash separator as a byte.
pub const SLASH_SEPARATOR_CHAR: u8 = b'/';

/// Reserved bucket name (internal routes live below it): the vendor name.
pub const SYS_RESERVED_BUCKET: &str = "s3lite";

/// Reserved bucket path: `SlashSeparator + sysReservedBucket`.
pub const SYS_RESERVED_BUCKET_PATH: &str = "/s3lite";

/// slashSeparator - lower-case spelling of [`SlashSeparator`] used by the directory-object helpers.
pub const SLASH_PATH_SEPARATOR: &str = "/";

/// Suffix under which a directory object ("prefix/") is stored on drive ("prefix__XLDIR__").
pub const GLOBAL_DIR_SUFFIX: &str = "__XLDIR__";

/// Largest part number of a multipart upload.
pub const GLOBAL_MAX_PART_ID: i32 = 10000;

// IsValidObjectName verifies an object name in accordance with Amazon's
// requirements. It cannot exceed 1024 characters and must be a valid UTF8
// string.
//
// See:
// http://docs.aws.amazon.com/AmazonS3/latest/dev/UsingMetadata.html
//
// You should avoid the following characters in a key name because of
// significant special handling for consistency across all
// applications.
//
// Rejects strings with following characters.
//
// - Backslash ("\")
//
// additionally s3.lite does not support object names with trailing SlashSeparator.
pub fn is_valid_object_name(object: &str) -> bool {
    if object.len() == 0 {
        return false;
    }
    if has_suffix(object, SLASH_SEPARATOR) {
        return false;
    }
    is_valid_object_prefix(object)
}

// IsValidObjectPrefix verifies whether the prefix is a valid object name.
// Its valid to have a empty prefix.
pub fn is_valid_object_prefix(object: &str) -> bool {
    if has_bad_path_component(object) {
        return false;
    }
    if object.contains("//") {
        return false;
    }
    // This is valid for AWS S3 but it will never
    // work with file systems, we will reject here
    // to return object name invalid rather than
    // a cryptic error from the file system.
    !object.contains('\0')
}

// HasSuffix - Suffix matcher, a case sensitive match.
pub fn has_suffix(text: &str, suffix: &str) -> bool {
    text.ends_with(suffix)
}

/// Whether `name` is one plain path segment: what a client may give as the name of one file or directory.
pub fn is_single_path_segment(name: &str) -> bool {
    !matches!(name, "" | "." | "..") && !name.contains(['/', '\\', '\0'])
}

// Check if the incoming path has bad path components,
// such as ".." and "."
pub fn has_bad_path_component(path: &str) -> bool {
    let path = path.as_bytes();
    let n = path.len();
    if n > 32 << 10 {
        // At 32K we are beyond reasonable.
        return true;
    }
    let mut i = 0;
    // Skip leading slashes (a backslash counts as a separator too, so it cannot hide a traversal)
    while i < n && matches!(path[i], SLASH_SEPARATOR_CHAR | b'\\') {
        i += 1;
    }

    while i < n {
        // Find the next segment
        let start = i;
        while i < n && !matches!(path[i], SLASH_SEPARATOR_CHAR | b'\\') {
            i += 1;
        }

        // Trim whitespace of segment
        let (mut segment_start, mut segment_end) = (start, i);
        while segment_start < segment_end && (path[segment_start] as char).is_whitespace() { // unicode.IsSpace(rune(path[i]))
            segment_start += 1;
        }
        while segment_end > segment_start && (path[segment_end - 1] as char).is_whitespace() {
            segment_end -= 1;
        }

        // Check for ".." or "."
        if matches!(&path[segment_start..segment_end], b".." | b".") {
            return true;
        }
        i += 1;
    }
    false
}

// On s3.lite a directory object is stored as a regular object with "__XLDIR__" suffix.
// For ex. "prefix/" is stored as "prefix__XLDIR__"
pub fn encode_dir_object(object: &str) -> String {
    if has_suffix(object, SLASH_PATH_SEPARATOR) {
        return object.strip_suffix(SLASH_PATH_SEPARATOR).unwrap().to_string() + GLOBAL_DIR_SUFFIX;
    }
    object.to_string()
}

// Reverse process of encodeDirObject()
pub fn decode_dir_object(object: &str) -> String {
    if has_suffix(object, GLOBAL_DIR_SUFFIX) {
        return object.strip_suffix(GLOBAL_DIR_SUFFIX).unwrap().to_string() + SLASH_PATH_SEPARATOR;
    }
    object.to_string()
}

pub fn is_dir_object(object: &str) -> bool {
    let mut object = object.to_string();
    let obj = encode_dir_object(&object);
    if obj != object {
        object = obj;
    }
    has_suffix(&object, GLOBAL_DIR_SUFFIX)
}

// isMaxPartNumber - Check if part ID is greater than the maximum allowed ID.
pub fn is_max_part_id(part_id: i32) -> bool {
    part_id > GLOBAL_MAX_PART_ID
}

#[cfg(test)]
mod tests {
    use super::*;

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
    let cp = crate::domain::kernel::pathx::clean(path);
    if cp == "." {
        return String::new();
    }
    cp
}

// Deleted Buckets prefix.
pub const DELETED_BUCKETS_PREFIX: &str = ".deleted";
