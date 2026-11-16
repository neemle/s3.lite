//! `metacacheReader::filter` (the cache-side listing: prefix, marker, delimiter, limit).
use super::common::*;
use s3lite_metacache::cmd::*;
use std::io::Read;
use tokio::io::AsyncWriteExt;

async fn tree() -> Vec<u8> {
    write_stream(vec![dir("x/"), live("x/a"), live("x/b"), deleted("x/c"), dir("y/"), live("y/z"), live("z")]).await
}

#[tokio::test]
async fn a_recursive_filter_returns_objects_up_to_the_limit() {
    env();
    let mut o = opts("b");
    o.Limit = 2;
    let (res, err) = reader(tree().await).filter(o);
    assert_eq!(names(&res.o), ["x/a", "x/b"]);
    assert!(err.is_none(), "more entries follow");
}

#[tokio::test]
async fn a_recursive_filter_stops_at_the_end_of_the_prefix_with_eof() {
    env();
    let mut o = opts("b");
    o.Prefix = "x/".to_string();
    o.Limit = 10;
    let (res, err) = reader(tree().await).filter(o);
    assert_eq!(names(&res.o), ["x/a", "x/b"], "the delete marker and the directories are left out");
    assert!(is_eof(&err.unwrap()));
}

#[tokio::test]
async fn a_recursive_filter_with_options_for_deleted_entries_and_directories() {
    env();
    let mut o = opts("b");
    o.Prefix = "x/".to_string();
    o.Limit = 10;
    o.InclDeleted = true;
    o.IncludeDirectories = true;
    let (res, _) = reader(tree().await).filter(o);
    assert_eq!(names(&res.o), ["x/", "x/a", "x/b", "x/c"]);
}

#[tokio::test]
async fn the_marker_starts_the_filter_at_the_first_entry_at_or_after_it() {
    env();
    let mut o = opts("b");
    o.Marker = "x/b".to_string();
    o.Limit = 10;
    let (res, _) = reader(tree().await).filter(o);
    assert_eq!(names(&res.o), ["x/b", "y/z", "z"]);
}

#[tokio::test]
async fn a_marker_or_prefix_past_the_last_entry_is_eof_with_nothing() {
    env();
    let mut o = opts("b");
    o.Marker = "zzz".to_string();
    let (res, err) = reader(tree().await).filter(o);
    assert!(res.o.is_empty());
    assert!(is_eof(&err.unwrap()));
    let mut p = opts("b");
    p.Prefix = "zzz".to_string();
    let (res, err) = reader(tree().await).filter(p);
    assert!(res.o.is_empty() && err.is_some());
}

#[tokio::test]
async fn a_delimited_listing_returns_the_entries_of_one_level() {
    env();
    let mut o = opts("b");
    o.Recursive = false;
    o.Separator = "/".to_string();
    o.IncludeDirectories = true;
    o.Limit = 10;
    let (res, err) = reader(tree().await).filter(o.clone());
    assert_eq!(names(&res.o), ["x/", "y/", "z"], "the top level: two common prefixes and one object");
    assert!(is_eof(&err.unwrap()), "the stream ended");

    o.Prefix = "x/".to_string();
    let (res, err) = reader(tree().await).filter(o.clone());
    assert_eq!(names(&res.o), ["x/", "x/a", "x/b"], "below x/: the delete marker is hidden");
    assert!(is_eof(&err.unwrap()), "y/ is past the prefix");

    o.IncludeDirectories = false;
    let (res, _) = reader(tree().await).filter(o);
    assert_eq!(names(&res.o), ["x/a", "x/b"]);
}

#[tokio::test]
async fn a_delimited_listing_stops_at_the_limit_without_eof() {
    env();
    let mut o = opts("b");
    o.Recursive = false;
    o.Separator = "/".to_string();
    o.IncludeDirectories = true;
    o.Limit = 1;
    let (res, err) = reader(tree().await).filter(o);
    assert_eq!(names(&res.o), ["x/"]);
    assert!(err.is_none(), "more entries exist, the caller resumes with a marker");
}

#[tokio::test]
async fn a_delimited_listing_of_deleted_entries_includes_them_on_request() {
    env();
    let mut o = opts("b");
    o.Recursive = false;
    o.Separator = "/".to_string();
    o.Prefix = "x/".to_string();
    o.InclDeleted = true;
    o.Limit = 10;
    let (res, _) = reader(tree().await).filter(o);
    assert_eq!(names(&res.o), ["x/a", "x/b", "x/c"]);
}
