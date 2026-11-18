//! `metacacheReader::filter` (the cache-side listing: prefix, marker, delimiter, limit).
use super::common::*;

async fn tree() -> Vec<u8> {
    write_stream(vec![dir("x/"), live("x/a"), live("x/b"), deleted("x/c"), dir("y/"), live("y/z"), live("z")]).await
}

#[tokio::test]
async fn a_recursive_filter_returns_objects_up_to_the_limit() {
    env();
    let mut o = opts("b");
    o.limit = 2;
    let (res, error) = reader(tree().await).filter(o);
    assert_eq!(names(&res.entries), ["x/a", "x/b"]);
    assert!(error.is_none(), "more entries follow");
}

#[tokio::test]
async fn a_recursive_filter_stops_at_the_end_of_the_prefix_with_eof() {
    env();
    let mut o = opts("b");
    o.prefix = "x/".to_string();
    o.limit = 10;
    let (res, error) = reader(tree().await).filter(o);
    assert_eq!(names(&res.entries), ["x/a", "x/b"], "the delete marker and the directories are left out");
    assert!(is_eof(&error.unwrap()));
}

#[tokio::test]
async fn a_recursive_filter_with_options_for_deleted_entries_and_directories() {
    env();
    let mut o = opts("b");
    o.prefix = "x/".to_string();
    o.limit = 10;
    o.incl_deleted = true;
    o.include_directories = true;
    let (res, _) = reader(tree().await).filter(o);
    assert_eq!(names(&res.entries), ["x/", "x/a", "x/b", "x/c"]);
}

#[tokio::test]
async fn the_marker_starts_the_filter_at_the_first_entry_at_or_after_it() {
    env();
    let mut o = opts("b");
    o.marker = "x/b".to_string();
    o.limit = 10;
    let (res, _) = reader(tree().await).filter(o);
    assert_eq!(names(&res.entries), ["x/b", "y/z", "z"]);
}

#[tokio::test]
async fn a_marker_or_prefix_past_the_last_entry_is_eof_with_nothing() {
    env();
    let mut o = opts("b");
    o.marker = "zzz".to_string();
    let (res, error) = reader(tree().await).filter(o);
    assert!(res.entries.is_empty());
    assert!(is_eof(&error.unwrap()));
    let mut p = opts("b");
    p.prefix = "zzz".to_string();
    let (res, error) = reader(tree().await).filter(p);
    assert!(res.entries.is_empty() && error.is_some());
}

#[tokio::test]
async fn a_delimited_listing_returns_the_entries_of_one_level() {
    env();
    let mut o = opts("b");
    o.recursive = false;
    o.separator = "/".to_string();
    o.include_directories = true;
    o.limit = 10;
    let (res, error) = reader(tree().await).filter(o.clone());
    assert_eq!(names(&res.entries), ["x/", "y/", "z"], "the top level: two common prefixes and one object");
    assert!(is_eof(&error.unwrap()), "the stream ended");

    o.prefix = "x/".to_string();
    let (res, error) = reader(tree().await).filter(o.clone());
    assert_eq!(names(&res.entries), ["x/", "x/a", "x/b"], "below x/: the delete marker is hidden");
    assert!(is_eof(&error.unwrap()), "y/ is past the prefix");

    o.include_directories = false;
    let (res, _) = reader(tree().await).filter(o);
    assert_eq!(names(&res.entries), ["x/a", "x/b"]);
}

#[tokio::test]
async fn a_delimited_listing_stops_at_the_limit_without_eof() {
    env();
    let mut o = opts("b");
    o.recursive = false;
    o.separator = "/".to_string();
    o.include_directories = true;
    o.limit = 1;
    let (res, error) = reader(tree().await).filter(o);
    assert_eq!(names(&res.entries), ["x/"]);
    assert!(error.is_none(), "more entries exist, the caller resumes with a marker");
}

#[tokio::test]
async fn a_delimited_listing_of_deleted_entries_includes_them_on_request() {
    env();
    let mut o = opts("b");
    o.recursive = false;
    o.separator = "/".to_string();
    o.prefix = "x/".to_string();
    o.incl_deleted = true;
    o.limit = 10;
    let (res, _) = reader(tree().await).filter(o);
    assert_eq!(names(&res.entries), ["x/a", "x/b", "x/c"]);
}
