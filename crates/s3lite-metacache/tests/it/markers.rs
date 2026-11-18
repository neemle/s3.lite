//! Listing continuation markers: `encodeMarker` appends a cache tag to the last returned name, `parseMarker` strips it and
//! restores the cache id, pool and set. The marker travels through clients, so every malformed shape must be harmless.
use super::common::*;
use s3lite_metacache::cmd::*;
use s3lite_testkit::catch_panic;

fn with_marker(m: &str) -> ListPathOptions {
    let mut o = opts("b");
    o.marker = m.to_string();
    o
}

#[test]
fn an_option_set_without_an_id_encodes_the_return_tag() {
    let o = opts("b");
    assert_eq!(o.encode_marker("photos/a.jpg"), "photos/a.jpg[minio_cache:v2,return:]");
}

#[test]
fn an_option_set_with_an_id_encodes_id_pool_and_set() {
    let mut o = opts("b");
    o.id = "0f0c3a1e-id".to_string();
    o.pool = 3;
    o.set = 7;
    assert_eq!(o.encode_marker("a/b"), "a/b[minio_cache:v2,id:0f0c3a1e-id,p:3,s:7]");
}

#[test]
fn an_encoded_marker_parses_back_to_name_id_pool_and_set() {
    let mut o = opts("b");
    o.id = "abc".to_string();
    o.pool = 2;
    o.set = 11;
    let encoded = o.encode_marker("dir/obj");

    let mut p = with_marker(&encoded);
    p.parse_marker();
    assert_eq!(p.marker, "dir/obj", "the tag is stripped from the marker");
    assert_eq!(p.id, "abc");
    assert_eq!((p.pool, p.set), (2, 11));
    assert!(!p.create, "an id marker resumes an existing cache");
}

#[test]
fn a_return_marker_starts_a_new_cache_with_a_fresh_uuid() {
    let mut p = with_marker("x[minio_cache:v2,return:]");
    p.parse_marker();
    assert_eq!(p.marker, "x");
    assert!(p.create, "a return marker asks for a new cache");
    assert_eq!(p.id.len(), 36, "a uuid was generated");
    let mut q = with_marker("x[minio_cache:v2,return:]");
    q.parse_marker();
    assert_ne!(p.id, q.id, "every parse generates its own id");
}

#[test]
fn a_marker_without_a_cache_tag_is_left_alone() {
    for m in ["", "plain/name", "name[other:tag]", "name[minio_cache:v1,id:x]", "[x]"] {
        let mut p = with_marker(m);
        p.parse_marker();
        assert_eq!(p.marker, m, "marker {m:?}");
        assert_eq!(p.id, "");
        assert!(!p.create);
    }
}

#[test]
fn a_bad_pool_or_set_number_discards_the_id_and_creates_a_new_cache() {
    for tag in ["p:x", "s:y"] {
        let mut p = with_marker(&format!("n[minio_cache:v2,id:keep,{tag}]"));
        p.parse_marker();
        assert_eq!(p.marker, "n");
        assert!(p.create, "{}", tag);
        assert_ne!(p.id, "keep", "{tag}");
        assert_eq!(p.id.len(), 36);
    }
}

#[test]
fn unknown_tags_and_a_foreign_version_inside_the_tag_are_ignored() {
    let mut p = with_marker("n[minio_cache:v2,future:1,id:keep,minio_cache:v9]");
    p.parse_marker();
    assert_eq!(p.marker, "n");
    assert_eq!(p.id, "keep");
    let mut q = with_marker("n[minio_cache:v2,single,id:k]");
    q.parse_marker();
    assert_eq!(q.id, "k", "an element without a colon is skipped");
}

#[test]
fn the_last_tag_in_the_marker_wins_and_the_rest_stays_in_the_name() {
    let mut p = with_marker("a[b]c[minio_cache:v2,id:z]");
    p.parse_marker();
    assert_eq!(p.marker, "a[b]c");
    assert_eq!(p.id, "z");
}

#[test]
fn an_unterminated_or_reversed_tag_is_a_plain_name_and_never_panics() {
    // Real bug (fixed): Go slices out of range here and panics; the marker is client input.
    for m in ["x[minio_cache:v2", "x[minio_cache:v2,id:a", "a]b[minio_cache:v2"] {
        let r = catch_panic(|| {
            let mut p = with_marker(m);
            p.parse_marker();
            p
        });
        let p = r.unwrap_or_else(|e| panic!("marker {m:?} panicked: {e}"));
        assert_eq!(p.marker, m, "the marker stays a literal name");
        assert_eq!(p.id, "");
        assert!(!p.create);
    }
}

#[test]
fn the_marker_tag_version_constant_is_v2() {
    assert_eq!(MARKER_TAG_VERSION, "v2");
}

#[test]
fn an_id_with_a_delimiter_character_still_encodes_but_cannot_be_parsed_back_whole() {
    // encodeMarker only logs for ids containing '[' ':' ','; the tag is written as is.
    let mut o = opts("b");
    o.id = "a:b".to_string();
    let enc = o.encode_marker("n");
    assert_eq!(enc, "n[minio_cache:v2,id:a:b,p:0,s:0]");
    let mut p = with_marker(&enc);
    p.parse_marker();
    assert_eq!(p.id, "a", "the id is cut at the first ':' of its own value");
}
