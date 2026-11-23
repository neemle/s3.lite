//! Listing continuation markers: `encodeMarker` appends a cache tag to the last returned name, `parseMarker` strips it and
//! restores the cache id, pool and set. The marker travels through clients, so every malformed shape must be harmless.
use crate::common::opts;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::cmd::MARKER_TAG_VERSION;
use s3lite_metacache::cmd::metacache_set::ListPathOptions;
use s3lite_testkit::catch_panic;

fn with_marker(marker: &str) -> ListPathOptions {
    let mut list_path_options = opts("b");
    list_path_options.marker = marker.to_string();
    list_path_options
}

#[test]
fn an_option_set_without_an_id_encodes_the_return_tag() {
    let list_path_options = opts("b");
    assert_eq!(list_path_options.encode_marker("photos/a.jpg"), "photos/a.jpg[minio_cache:v2,return:]");
}

#[test]
fn an_option_set_with_an_id_encodes_id_pool_and_set() {
    let mut list_path_options = opts("b");
    list_path_options.id = "0f0c3a1e-id".to_string();
    list_path_options.pool = 3;
    list_path_options.set = 7;
    assert_eq!(list_path_options.encode_marker("a/b"), "a/b[minio_cache:v2,id:0f0c3a1e-id,p:3,s:7]");
}

#[test]
fn an_encoded_marker_parses_back_to_name_id_pool_and_set() {
    let mut list_path_options = opts("b");
    list_path_options.id = "abc".to_string();
    list_path_options.pool = 2;
    list_path_options.set = 11;
    let encoded = list_path_options.encode_marker("dir/obj");

    let mut stripped_options = with_marker(&encoded);
    stripped_options.parse_marker();
    assert_eq!(stripped_options.marker, "dir/obj", "the tag is stripped from the marker");
    assert_eq!(stripped_options.id, "abc");
    assert_eq!((stripped_options.pool, stripped_options.set), (2, 11));
    assert!(!stripped_options.create, "an id marker resumes an existing cache");
}

#[test]
fn a_return_marker_starts_a_new_cache_with_a_fresh_uuid() {
    let mut list_path_options = with_marker("x[minio_cache:v2,return:]");
    list_path_options.parse_marker();
    assert_eq!(list_path_options.marker, "x");
    assert!(list_path_options.create, "a return marker asks for a new cache");
    assert_eq!(list_path_options.id.len(), 36, "a uuid was generated");
    let mut second_options = with_marker("x[minio_cache:v2,return:]");
    second_options.parse_marker();
    assert_ne!(list_path_options.id, second_options.id, "every parse generates its own id");
}

#[test]
fn a_marker_without_a_cache_tag_is_left_alone() {
    for marker_text in ["", "plain/name", "name[other:tag]", "name[minio_cache:v1,id:x]", "[x]"] {
        let mut list_path_options = with_marker(marker_text);
        list_path_options.parse_marker();
        assert_eq!(list_path_options.marker, marker_text, "marker {marker_text:?}");
        assert_eq!(list_path_options.id, "");
        assert!(!list_path_options.create);
    }
}

#[test]
fn a_bad_pool_or_set_number_discards_the_id_and_creates_a_new_cache() {
    for tag in ["p:x", "s:y"] {
        let mut list_path_options = with_marker(&format!("n[minio_cache:v2,id:keep,{tag}]"));
        list_path_options.parse_marker();
        assert_eq!(list_path_options.marker, "n");
        assert!(list_path_options.create, "{}", tag);
        assert_ne!(list_path_options.id, "keep", "{tag}");
        assert_eq!(list_path_options.id.len(), 36);
    }
}

#[test]
fn unknown_tags_and_a_foreign_version_inside_the_tag_are_ignored() {
    let mut list_path_options = with_marker("n[minio_cache:v2,future:1,id:keep,minio_cache:v9]");
    list_path_options.parse_marker();
    assert_eq!(list_path_options.marker, "n");
    assert_eq!(list_path_options.id, "keep");
    let mut odd_options = with_marker("n[minio_cache:v2,single,id:k]");
    odd_options.parse_marker();
    assert_eq!(odd_options.id, "k", "an element without a colon is skipped");
}

#[test]
fn the_last_tag_in_the_marker_wins_and_the_rest_stays_in_the_name() {
    let mut list_path_options = with_marker("a[b]c[minio_cache:v2,id:z]");
    list_path_options.parse_marker();
    assert_eq!(list_path_options.marker, "a[b]c");
    assert_eq!(list_path_options.id, "z");
}

#[test]
fn an_unterminated_or_reversed_tag_is_a_plain_name_and_never_panics() {
    // Real bug (fixed): Go slices out of range here and panics; the marker is client input.
    for marker_text in ["x[minio_cache:v2", "x[minio_cache:v2,id:a", "a]b[minio_cache:v2"] {
        let caught = catch_panic(|| {
            let mut parsed = with_marker(marker_text);
            parsed.parse_marker();
            parsed
        });
        let parsed = caught.unwrap_or_else(|error| panic!("marker {marker_text:?} panicked: {error}"));
        assert_eq!(parsed.marker, marker_text, "the marker stays a literal name");
        assert_eq!(parsed.id, "");
        assert!(!parsed.create);
    }
}

#[test]
fn the_marker_tag_version_constant_is_v2() {
    assert_eq!(MARKER_TAG_VERSION, "v2");
}

#[test]
fn an_id_with_a_delimiter_character_still_encodes_but_cannot_be_parsed_back_whole() {
    // encodeMarker only logs for ids containing '[' ':' ','; the tag is written as is.
    let mut list_path_options = opts("b");
    list_path_options.id = "a:b".to_string();
    let enc = list_path_options.encode_marker("n");
    assert_eq!(enc, "n[minio_cache:v2,id:a:b,p:0,s:0]");
    let mut parsed_options = with_marker(&enc);
    parsed_options.parse_marker();
    assert_eq!(parsed_options.id, "a", "the id is cut at the first ':' of its own value");
}
