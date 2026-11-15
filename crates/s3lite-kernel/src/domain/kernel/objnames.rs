//! Object-name and reserved-path constants shared by the storage layout and the inter-node REST routes.
//!
//! They are part of the frozen on-wire / on-disk vocabulary (REST route prefixes are built from them), so the values
//! must never change. They live in the kernel so that the vocabulary crates below the service layer (for example
//! `s3lite-rpc-proto`) can use them without depending on the root crate's handler files.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

/// SlashSeparator - slash separator.
pub const SlashSeparator: &str = "/";

/// SlashSeparatorChar - slash separator as a byte.
pub const SlashSeparatorChar: u8 = b'/';

/// Reserved bucket name (internal routes live below it).
pub const sysReservedBucket: &str = "minio";

/// Reserved bucket path: `SlashSeparator + sysReservedBucket`.
pub const sysReservedBucketPath: &str = "/minio";

/// slashSeparator - lower-case spelling of [`SlashSeparator`] used by the directory-object helpers.
pub const slashSeparator: &str = "/";

/// s3.lite meta bucket.
pub const sysMetaBucket: &str = ".minio.sys";

/// Suffix under which a directory object ("prefix/") is stored on drive ("prefix__XLDIR__").
pub const globalDirSuffix: &str = "__XLDIR__";

/// `std::env::consts::OS` spelling of Windows (path matching is case-insensitive there).
pub const globalWindowsOSName: &str = "windows";

/// Largest part number of a multipart upload.
pub const globalMaxPartID: i32 = 10000;

// isSrvBucket returns true if given bucket is a s3.lite internal
// bucket and false otherwise.
pub fn isSysMetaBucketName(bucket: &str) -> bool {
    bucket.starts_with(sysMetaBucket)
}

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
pub fn IsValidObjectName(object: &str) -> bool {
    if object.len() == 0 {
        return false;
    }
    if HasSuffix(object, SlashSeparator) {
        return false;
    }
    IsValidObjectPrefix(object)
}

// IsValidObjectPrefix verifies whether the prefix is a valid object name.
// Its valid to have a empty prefix.
pub fn IsValidObjectPrefix(object: &str) -> bool {
    if hasBadPathComponent(object) {
        return false;
    }
    if std::str::from_utf8(object.as_bytes()).is_err() {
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

// HasSuffix - Suffix matcher string matches suffix in a platform specific way.
// For example on windows since its case insensitive we are supposed
// to do case insensitive checks.
pub fn HasSuffix(s: &str, suffix: &str) -> bool {
    if std::env::consts::OS == globalWindowsOSName {
        return s.to_lowercase().ends_with(&suffix.to_lowercase());
    }
    s.ends_with(suffix)
}

// Check if the incoming path has bad path components,
// such as ".." and "."
pub fn hasBadPathComponent(path: &str) -> bool {
    let path = path.as_bytes();
    let n = path.len();
    if n > 32 << 10 {
        // At 32K we are beyond reasonable.
        return true;
    }
    let mut i = 0;
    // Skip leading slashes (for sake of Windows \ is included as well)
    while i < n && (path[i] == SlashSeparatorChar || path[i] == b'\\') {
        i += 1;
    }

    while i < n {
        // Find the next segment
        let start = i;
        while i < n && path[i] != SlashSeparatorChar && path[i] != b'\\' {
            i += 1;
        }

        // Trim whitespace of segment
        let (mut segmentStart, mut segmentEnd) = (start, i);
        while segmentStart < segmentEnd && (path[segmentStart] as char).is_whitespace() { // unicode.IsSpace(rune(path[i]))
            segmentStart += 1;
        }
        while segmentEnd > segmentStart && (path[segmentEnd - 1] as char).is_whitespace() {
            segmentEnd -= 1;
        }

        // Check for ".." or "."
        if segmentEnd - segmentStart == 2 && path[segmentStart] == b'.' && path[segmentStart + 1] == b'.' {
            return true;
        } else if segmentEnd - segmentStart == 1 && path[segmentStart] == b'.' {
            return true;
        }
        i += 1;
    }
    false
}

// On s3.lite a directory object is stored as a regular object with "__XLDIR__" suffix.
// For ex. "prefix/" is stored as "prefix__XLDIR__"
pub fn encodeDirObject(object: &str) -> String {
    if HasSuffix(object, slashSeparator) {
        return object.strip_suffix(slashSeparator).unwrap().to_string() + globalDirSuffix;
    }
    object.to_string()
}

// Reverse process of encodeDirObject()
pub fn decodeDirObject(object: &str) -> String {
    if HasSuffix(object, globalDirSuffix) {
        return object.strip_suffix(globalDirSuffix).unwrap().to_string() + slashSeparator;
    }
    object.to_string()
}

pub fn isDirObject(object: &str) -> bool {
    let mut object = object.to_string();
    let obj = encodeDirObject(&object);
    if obj != object {
        object = obj;
    }
    HasSuffix(&object, globalDirSuffix)
}

// isMaxPartNumber - Check if part ID is greater than the maximum allowed ID.
pub fn isMaxPartID(partID: i32) -> bool {
    partID > globalMaxPartID
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reserved_path_is_slash_plus_bucket() {
        assert_eq!(sysReservedBucketPath, format!("{}{}", SlashSeparator, sysReservedBucket));
        assert_eq!(SlashSeparatorChar, SlashSeparator.as_bytes()[0]);
    }

    #[test]
    fn dir_object_round_trip() {
        assert_eq!(encodeDirObject("a/b/"), "a/b__XLDIR__");
        assert_eq!(encodeDirObject("a/b"), "a/b");
        assert_eq!(decodeDirObject("a/b__XLDIR__"), "a/b/");
        assert_eq!(decodeDirObject("a/b"), "a/b");
        assert!(isDirObject("a/b/"));
        assert!(isDirObject("a/b__XLDIR__"));
        assert!(!isDirObject("a/b"));
    }

    #[test]
    fn has_suffix_is_case_sensitive_off_windows() {
        assert!(HasSuffix("abc", "bc"));
        if std::env::consts::OS != globalWindowsOSName {
            assert!(!HasSuffix("abC", "bc"));
        }
    }

    #[test]
    fn object_name_validity() {
        assert!(IsValidObjectName("a/b"));
        assert!(!IsValidObjectName(""));
        assert!(!IsValidObjectName("a/b/"), "trailing slash is not an object name");
        assert!(IsValidObjectPrefix("a/b/"));
        assert!(IsValidObjectPrefix(""));
        assert!(!IsValidObjectPrefix("a//b"));
        assert!(!IsValidObjectPrefix("a/../b"));
        assert!(!IsValidObjectPrefix("a\0b"));
    }

    #[test]
    fn bad_path_components() {
        assert!(hasBadPathComponent(".."));
        assert!(hasBadPathComponent("a/./b"));
        assert!(hasBadPathComponent(r"a\..\b"));
        assert!(hasBadPathComponent("a/ .. /b"));
        assert!(!hasBadPathComponent("a/..b/c"));
        assert!(!hasBadPathComponent("/a/b"));
        assert!(hasBadPathComponent(&"a".repeat(33 << 10)));
    }

    #[test]
    fn meta_bucket_and_part_id() {
        assert!(isSysMetaBucketName(".minio.sys"));
        assert!(isSysMetaBucketName(".minio.sys/tmp"));
        assert!(!isSysMetaBucketName("photos"));
        assert!(!isMaxPartID(10000));
        assert!(isMaxPartID(10001));
    }
}

/// retainSlash - retains slash from a path.
pub fn retainSlash(s: &str) -> String {
    if s == "" {
        return s.to_string();
    }
    format!("{}{}", s.strip_suffix(SlashSeparator).unwrap_or(s), SlashSeparator)
}

/// path2BucketObjectWithBasePath returns bucket and prefix, if any, of a 'path'. basePath is trimmed from the front of
/// the 'path'.
pub fn path2BucketObjectWithBasePath(basePath: &str, path: &str) -> (String, String) {
    let path = path.strip_prefix(basePath).unwrap_or(path);
    let path = path.strip_prefix(SlashSeparator).unwrap_or(path);
    let m = path.find(SlashSeparator);
    match m {
        None => (path.to_string(), String::new()),
        Some(m) => (path[..m].to_string(), path[m + SlashSeparator.len()..].to_string()),
    }
}

/// path2BucketObject returns bucket and prefix, if any, of a 'path'.
pub fn path2BucketObject(s: &str) -> (String, String) {
    path2BucketObjectWithBasePath("", s)
}

/// pathClean is like path.Clean but does not return "." for empty inputs, instead returns "empty" as is.
pub fn pathClean(p: &str) -> String {
    let cp = crate::domain::kernel::pathx::clean(p);
    if cp == "." {
        return String::new();
    }
    cp
}
