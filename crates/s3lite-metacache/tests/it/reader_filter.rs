//! `metacacheReader::filter` (the cache-side listing: prefix, marker, delimiter, limit).
use crate::common::{deleted, dir, env, is_eof, live, names, opts, reader, write_stream};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;

async fn tree() -> Vec<u8> {
    write_stream(vec![dir("x/"), live("x/a"), live("x/b"), deleted("x/c"), dir("y/"), live("y/z"), live("z")]).await
}

#[tokio::test]
async fn a_recursive_filter_returns_objects_up_to_the_limit() {
    env();
    let mut list_path_options = opts("b");
    list_path_options.limit = 2;
    let (res, error) = reader(tree().await).filter(list_path_options);
    assert_eq!(names(&res.entries), ["x/a", "x/b"]);
    assert!(error.is_none(), "more entries follow");
}

#[tokio::test]
async fn a_recursive_filter_stops_at_the_end_of_the_prefix_with_eof() {
    env();
    let mut list_path_options = opts("b");
    list_path_options.prefix = "x/".to_string();
    list_path_options.limit = 10;
    let (res, error) = reader(tree().await).filter(list_path_options);
    assert_eq!(names(&res.entries), ["x/a", "x/b"], "the delete marker and the directories are left out");
    assert!(is_eof(&error.unwrap()));
}

#[tokio::test]
async fn a_recursive_filter_with_options_for_deleted_entries_and_directories() {
    env();
    let mut list_path_options = opts("b");
    list_path_options.prefix = "x/".to_string();
    list_path_options.limit = 10;
    list_path_options.incl_deleted = true;
    list_path_options.include_directories = true;
    let (res, _) = reader(tree().await).filter(list_path_options);
    assert_eq!(names(&res.entries), ["x/", "x/a", "x/b", "x/c"]);
}

#[tokio::test]
async fn the_marker_starts_the_filter_at_the_first_entry_at_or_after_it() {
    env();
    let mut list_path_options = opts("b");
    list_path_options.marker = "x/b".to_string();
    list_path_options.limit = 10;
    let (res, _) = reader(tree().await).filter(list_path_options);
    assert_eq!(names(&res.entries), ["x/b", "y/z", "z"]);
}

#[tokio::test]
async fn a_marker_or_prefix_past_the_last_entry_is_eof_with_nothing() {
    env();
    let mut list_path_options = opts("b");
    list_path_options.marker = "zzz".to_string();
    let (res, error) = reader(tree().await).filter(list_path_options);
    assert!(res.entries.is_empty());
    assert!(is_eof(&error.unwrap()));
    let mut prefix_options = opts("b");
    prefix_options.prefix = "zzz".to_string();
    let (res, error) = reader(tree().await).filter(prefix_options);
    assert!(res.entries.is_empty() && error.is_some());
}

#[tokio::test]
async fn a_delimited_listing_returns_the_entries_of_one_level() {
    env();
    let mut list_path_options = opts("b");
    list_path_options.recursive = false;
    list_path_options.separator = "/".to_string();
    list_path_options.include_directories = true;
    list_path_options.limit = 10;
    let (res, error) = reader(tree().await).filter(list_path_options.clone());
    assert_eq!(names(&res.entries), ["x/", "y/", "z"], "the top level: two common prefixes and one object");
    assert!(is_eof(&error.unwrap()), "the stream ended");

    list_path_options.prefix = "x/".to_string();
    let (res, error) = reader(tree().await).filter(list_path_options.clone());
    assert_eq!(names(&res.entries), ["x/", "x/a", "x/b"], "below x/: the delete marker is hidden");
    assert!(is_eof(&error.unwrap()), "y/ is past the prefix");

    list_path_options.include_directories = false;
    let (res, _) = reader(tree().await).filter(list_path_options);
    assert_eq!(names(&res.entries), ["x/a", "x/b"]);
}

#[tokio::test]
async fn a_delimited_listing_stops_at_the_limit_without_eof() {
    env();
    let mut list_path_options = opts("b");
    list_path_options.recursive = false;
    list_path_options.separator = "/".to_string();
    list_path_options.include_directories = true;
    list_path_options.limit = 1;
    let (res, error) = reader(tree().await).filter(list_path_options);
    assert_eq!(names(&res.entries), ["x/"]);
    assert!(error.is_none(), "more entries exist, the caller resumes with a marker");
}

#[tokio::test]
async fn a_delimited_listing_of_deleted_entries_includes_them_on_request() {
    env();
    let mut list_path_options = opts("b");
    list_path_options.recursive = false;
    list_path_options.separator = "/".to_string();
    list_path_options.prefix = "x/".to_string();
    list_path_options.incl_deleted = true;
    list_path_options.limit = 10;
    let (res, _) = reader(tree().await).filter(list_path_options);
    assert_eq!(names(&res.entries), ["x/a", "x/b", "x/c"]);
}

#[tokio::test]
async fn a_delimited_listing_that_reaches_the_limit_at_the_end_of_the_stream_is_complete() {
    env();
    let mut list_path_options = opts("b");
    list_path_options.recursive = false;
    list_path_options.separator = "/".to_string();
    list_path_options.limit = 1;
    let (res, error) = reader(write_stream(vec![live("a")]).await).filter(list_path_options);
    assert_eq!(names(&res.entries), ["a"]);
    assert!(is_eof(&error.expect("nothing follows the limit: EOF")));
}

#[tokio::test]
async fn a_delimited_listing_hides_directories_and_delete_markers_by_its_options() {
    env();
    let bytes = write_stream(vec![live("a"), deleted("d/"), deleted("m"), live("n"), dir("z/")]).await;
    // (versioned, include directories, include deleted) -> the listed names
    let table: [(bool, bool, bool, &[&str]); 6] = [
        (false, false, false, &["a", "n"]),
        (true, false, false, &["a", "d/", "n"]),
        (false, true, false, &["a", "d/", "n", "z/"]),
        (false, false, true, &["a", "m", "n"]),
        (true, false, true, &["a", "d/", "m", "n"]),
        (true, true, true, &["a", "d/", "m", "n", "z/"]),
    ];
    for (versioned, include_directories, incl_deleted, want) in table {
        let mut list_path_options = opts("b");
        list_path_options.recursive = false;
        list_path_options.separator = "/".to_string();
        list_path_options.limit = 10;
        (list_path_options.versioned, list_path_options.include_directories, list_path_options.incl_deleted) = (versioned, include_directories, incl_deleted);
        let (res, error) = reader(bytes.clone()).filter(list_path_options);
        assert_eq!(names(&res.entries), want, "versioned {versioned}, directories {include_directories}, deleted {incl_deleted}");
        assert!(is_eof(&error.unwrap()));
    }
}
