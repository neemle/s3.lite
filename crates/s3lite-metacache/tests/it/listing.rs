//! Turning sorted cache entries into the objects and common prefixes a listing response is built from
//! (`fileInfos` for ListObjects, `fileInfoVersions` for ListObjectVersions).
use super::common::*;
use s3lite_metacache::cmd::*;

fn tree() -> MetaCacheEntriesSorted {
    sorted(vec![
        dir("a/"),
        live("a/1"),
        live("a/2"),
        live("b"),
        deleted("c"),
        obj("d", &[(1, 100, false), (2, 200, false), (3, 300, false)]),
        dir("e/"),
    ])
}

#[tokio::test]
async fn without_a_delimiter_every_object_is_listed_flat_and_directories_are_not() {
    env();
    let mut t = tree();
    let got = t.file_infos(&ListScope { host: env(), bucket: "bkt", prefix: "", delimiter: "" }).await;
    let n: Vec<&str> = got.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(n, ["a/1", "a/2", "b", "c", "d"], "directories never appear without a delimiter");
    assert!(got.iter().all(|o| !o.is_dir && o.bucket == "bkt"));
    assert_eq!(got[2].size, 10);
    let c = got.iter().find(|o| o.name == "c").unwrap();
    assert!(c.delete_marker, "a delete marker is converted as is; hiding it is the filter's job");
}

#[tokio::test]
async fn with_a_delimiter_everything_below_the_first_separator_collapses_to_one_prefix() {
    env();
    let mut t = tree();
    let got = t.file_infos(&ListScope { host: env(), bucket: "bkt", prefix: "", delimiter: "/" }).await;
    let n: Vec<(&str, bool)> = got.iter().map(|o| (o.name.as_str(), o.is_dir)).collect();
    assert_eq!(n, [("a/", true), ("b", false), ("c", false), ("d", false), ("e/", true)]);
}

#[tokio::test]
async fn a_prefix_moves_the_collapse_point_below_it() {
    env();
    let mut t = sorted(vec![live("p/a/1"), live("p/a/2"), live("p/b"), live("p/c/3")]);
    let got = t.file_infos(&ListScope { host: env(), bucket: "bkt", prefix: "p/", delimiter: "/" }).await;
    let n: Vec<(&str, bool)> = got.iter().map(|o| (o.name.as_str(), o.is_dir)).collect();
    assert_eq!(n, [("p/a/", true), ("p/b", false), ("p/c/", true)]);
}

#[tokio::test]
async fn an_undecodable_object_is_skipped_not_listed() {
    env();
    let mut bad = live("bad");
    bad.metadata.truncate(6);
    let mut t = sorted(vec![live("a"), bad, live("z")]);
    let got = t.file_infos(&ListScope { host: env(), bucket: "bkt", prefix: "", delimiter: "" }).await;
    let n: Vec<&str> = got.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(n, ["a", "z"]);
}

#[tokio::test]
async fn the_latest_version_of_an_object_is_the_newest() {
    env();
    let mut t = sorted(vec![obj("d", &[(1, 100, false), (3, 300, false), (2, 200, false)])]);
    let got = t.file_infos(&ListScope { host: env(), bucket: "bkt", prefix: "", delimiter: "" }).await;
    assert_eq!(got[0].version_id, vid(3), "newest mod time");
    assert!(got[0].is_latest);
}

#[tokio::test]
async fn versions_are_listed_newest_first_per_object() {
    env();
    let mut t = tree();
    let got = t.file_info_versions(&ListScope { host: env(), bucket: "bkt", prefix: "", delimiter: "" }, "").await;
    let n: Vec<(&str, String, bool)> = got.iter().map(|o| (o.name.as_str(), o.version_id.clone(), o.delete_marker)).collect();
    assert_eq!(
        n,
        [
            ("a/1", vid(1), false),
            ("a/2", vid(1), false),
            ("b", vid(1), false),
            ("c", vid(2), true), // the delete marker is the newest version
            ("c", vid(1), false),
            ("d", vid(3), false),
            ("d", vid(2), false),
            ("d", vid(1), false),
        ]
    );
}

#[tokio::test]
async fn versions_with_a_delimiter_collapse_prefixes_like_the_plain_listing() {
    env();
    let mut t = tree();
    let got = t.file_info_versions(&ListScope { host: env(), bucket: "bkt", prefix: "", delimiter: "/" }, "").await;
    let n: Vec<(&str, bool)> = got.iter().map(|o| (o.name.as_str(), o.is_dir)).collect();
    assert_eq!(n, [("a/", true), ("b", false), ("c", false), ("c", false), ("d", false), ("d", false), ("d", false), ("e/", true)]);
}

#[tokio::test]
async fn the_version_marker_resumes_after_that_version_of_the_first_object_only() {
    env();
    let mut t = sorted(vec![obj("d", &[(1, 100, false), (2, 200, false), (3, 300, false)]), obj("e", &[(1, 100, false), (2, 200, false)])]);
    let got = t.file_info_versions(&ListScope { host: env(), bucket: "bkt", prefix: "", delimiter: "" }, &vid(3)).await;
    let n: Vec<(&str, String)> = got.iter().map(|o| (o.name.as_str(), o.version_id.clone())).collect();
    assert_eq!(n, [("d", vid(2)), ("d", vid(1)), ("e", vid(2)), ("e", vid(1))], "the marker skips d's newest version only");

    // an unknown version id changes nothing
    let mut t = sorted(vec![obj("d", &[(1, 100, false), (2, 200, false)])]);
    let got = t.file_info_versions(&ListScope { host: env(), bucket: "bkt", prefix: "", delimiter: "" }, &vid(99)).await;
    assert_eq!(got.len(), 2);
}
