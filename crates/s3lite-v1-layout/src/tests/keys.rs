//! Node 1 part 3 (stored names) and node 4A section 3 (name rules).

use super::support::layout;
use s3lite_ports::ports::layout::LayoutFormat;
use s3lite_stored_model::LayoutError;

#[test]
fn a_key_is_stored_as_written_and_a_folder_takes_the_suffix_for_its_final_slash() {
    let format = layout("");
    for (key, stored) in [
        ("a", "a"),
        ("a/b/c.txt", "a/b/c.txt"),
        ("folder/", "folder__XLDIR__"),
        ("a/b/", "a/b__XLDIR__"),
        ("a__XLDIR__/b", "a__XLDIR__/b"),
        ("...", "..."),
        (".hidden/..x", ".hidden/..x"),
        ("sp ace/ünïcode", "sp ace/ünïcode"),
        ("a\\b", "a\\b"),
    ] {
        assert_eq!(format.stored_name(key).unwrap(), stored, "{key}");
        assert_eq!(format.object_key(stored), key, "{stored}");
    }
}

#[test]
fn a_listing_turns_only_the_final_suffix_back_into_a_slash() {
    let format = layout("");
    assert_eq!(format.object_key("a__XLDIR____XLDIR__"), "a__XLDIR__/");
    assert_eq!(format.object_key("__XLDIR__a"), "__XLDIR__a");
    assert_eq!(format.object_key("a__xldir__"), "a__xldir__");
}

#[test]
fn a_key_that_is_not_a_clean_path_is_refused() {
    let format = layout("");
    for key in [
        "", "/", "//", ".", "..", "./", "../", "/a", "a//b", "a//", "a/./b", "a/../b", "a/..", "../a", "a/.",
    ] {
        assert_eq!(format.stored_name(key), Err(LayoutError::InvalidPath), "{key:?}");
        assert_eq!(
            format.object_directory("bucket", key),
            Err(LayoutError::InvalidPath),
            "{key:?}"
        );
    }
}

#[test]
fn a_path_segment_is_at_most_255_characters() {
    let format = layout("");
    let fits = "n".repeat(255);
    let long = "n".repeat(256);
    assert_eq!(
        format.stored_name(&format!("a/{fits}/b")).unwrap(),
        format!("a/{fits}/b")
    );
    assert_eq!(
        format.stored_name(&format!("a/{long}/b")),
        Err(LayoutError::NameTooLong)
    );
    assert_eq!(format.stored_name(&long), Err(LayoutError::NameTooLong));
    // characters, not bytes
    assert!(format.stored_name(&"é".repeat(255)).is_ok());
    assert_eq!(format.stored_name(&"é".repeat(256)), Err(LayoutError::NameTooLong));
}

#[test]
fn the_length_of_a_folder_segment_counts_the_stored_suffix() {
    let format = layout("");
    assert!(format.stored_name(&format!("{}/", "n".repeat(246))).is_ok());
    assert_eq!(
        format.stored_name(&format!("{}/", "n".repeat(247))),
        Err(LayoutError::NameTooLong)
    );
}

#[test]
fn an_object_directory_lies_under_its_bucket() {
    let format = layout("");
    assert_eq!(
        format.object_directory("data1", "big/multi.bin").unwrap(),
        "data1/big/multi.bin"
    );
    assert_eq!(
        format.object_directory("plain", "folder/").unwrap(),
        "plain/folder__XLDIR__"
    );
    let system = format.object_directory(".s3lite.sys", "config/config.json").unwrap();
    assert_eq!(system, ".s3lite.sys/config/config.json");
}

#[test]
fn a_volume_name_is_one_clean_segment_of_at_least_three_bytes() {
    let format = layout("");
    for bucket in ["", ".", "..", "ab", "a/b", "abc/", "/abc", "abc/.."] {
        let refused = format.object_directory(bucket, "key");
        assert_eq!(refused, Err(LayoutError::InvalidVolume), "{bucket:?}");
    }
    assert!(format.object_directory("abc", "key").is_ok());
    assert!(format.object_directory("é1", "key").is_ok());
    assert!(format.object_directory(&"b".repeat(255), "key").is_ok());
    assert_eq!(
        format.object_directory(&"b".repeat(256), "key"),
        Err(LayoutError::NameTooLong)
    );
}
