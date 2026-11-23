//! Turning sorted cache entries into the objects and common prefixes a listing response is built from
//! (`fileInfos` for ListObjects, `fileInfoVersions` for ListObjectVersions).
use async_trait::async_trait;
use crate::common::{deleted, dir, env, live, obj, obj_with_info, sorted, vid};
use s3lite_metacache::cmd::{ListScope, MetaCacheEntriesSorted, MetaCacheEntry};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;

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
    let mut meta_cache_entries_sorted = tree();
    let got = meta_cache_entries_sorted.file_infos(&ListScope { host: env(), bucket: "bkt", prefix: "", delimiter: "" }).await;
    let n: Vec<&str> = got.iter().map(|listed| listed.name.as_str()).collect();
    assert_eq!(n, ["a/1", "a/2", "b", "c", "d"], "directories never appear without a delimiter");
    assert!(got.iter().all(|listed| !listed.is_dir && listed.bucket == "bkt"));
    assert_eq!(got[2].size, 10);
    let test_got = got.iter().find(|listed| listed.name == "c").unwrap();
    assert!(test_got.delete_marker, "a delete marker is converted as is; hiding it is the filter's job");
}

#[tokio::test]
async fn with_a_delimiter_everything_below_the_first_separator_collapses_to_one_prefix() {
    env();
    let mut meta_cache_entries_sorted = tree();
    let got = meta_cache_entries_sorted.file_infos(&ListScope { host: env(), bucket: "bkt", prefix: "", delimiter: "/" }).await;
    let n: Vec<(&str, bool)> = got.iter().map(|listed| (listed.name.as_str(), listed.is_dir)).collect();
    assert_eq!(n, [("a/", true), ("b", false), ("c", false), ("d", false), ("e/", true)]);
}

#[tokio::test]
async fn a_prefix_moves_the_collapse_point_below_it() {
    env();
    let mut meta_cache_entries_sorted = sorted(vec![live("p/a/1"), live("p/a/2"), live("p/b"), live("p/c/3")]);
    let got = meta_cache_entries_sorted.file_infos(&ListScope { host: env(), bucket: "bkt", prefix: "p/", delimiter: "/" }).await;
    let n: Vec<(&str, bool)> = got.iter().map(|listed| (listed.name.as_str(), listed.is_dir)).collect();
    assert_eq!(n, [("p/a/", true), ("p/b", false), ("p/c/", true)]);
}

#[tokio::test]
async fn an_undecodable_object_is_skipped_not_listed() {
    env();
    let mut bad = live("bad");
    bad.metadata.truncate(6);
    let mut meta_cache_entries_sorted = sorted(vec![live("a"), bad, live("z")]);
    let got = meta_cache_entries_sorted.file_infos(&ListScope { host: env(), bucket: "bkt", prefix: "", delimiter: "" }).await;
    let n: Vec<&str> = got.iter().map(|listed| listed.name.as_str()).collect();
    assert_eq!(n, ["a", "z"]);
}

#[tokio::test]
async fn the_latest_version_of_an_object_is_the_newest() {
    env();
    let mut meta_cache_entries_sorted = sorted(vec![obj("d", &[(1, 100, false), (3, 300, false), (2, 200, false)])]);
    let got = meta_cache_entries_sorted.file_infos(&ListScope { host: env(), bucket: "bkt", prefix: "", delimiter: "" }).await;
    assert_eq!(got[0].version_id, vid(3), "newest mod time");
    assert!(got[0].is_latest);
}

#[tokio::test]
async fn versions_are_listed_newest_first_per_object() {
    env();
    let mut meta_cache_entries_sorted = tree();
    let got = meta_cache_entries_sorted.file_info_versions(&ListScope { host: env(), bucket: "bkt", prefix: "", delimiter: "" }, "").await;
    let n: Vec<(&str, String, bool)> = got.iter().map(|listed| (listed.name.as_str(), listed.version_id.clone(), listed.delete_marker)).collect();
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
    let mut meta_cache_entries_sorted = tree();
    let got = meta_cache_entries_sorted.file_info_versions(&ListScope { host: env(), bucket: "bkt", prefix: "", delimiter: "/" }, "").await;
    let n: Vec<(&str, bool)> = got.iter().map(|listed| (listed.name.as_str(), listed.is_dir)).collect();
    assert_eq!(n, [("a/", true), ("b", false), ("c", false), ("c", false), ("d", false), ("d", false), ("d", false), ("e/", true)]);
}

#[tokio::test]
async fn the_version_marker_resumes_after_that_version_of_the_first_object_only() {
    env();
    let mut meta_cache_entries_sorted = sorted(vec![obj("d", &[(1, 100, false), (2, 200, false), (3, 300, false)]), obj("e", &[(1, 100, false), (2, 200, false)])]);
    let got = meta_cache_entries_sorted.file_info_versions(&ListScope { host: env(), bucket: "bkt", prefix: "", delimiter: "" }, &vid(3)).await;
    let n: Vec<(&str, String)> = got.iter().map(|listed| (listed.name.as_str(), listed.version_id.clone())).collect();
    assert_eq!(n, [("d", vid(2)), ("d", vid(1)), ("e", vid(2)), ("e", vid(1))], "the marker skips d's newest version only");

    // an unknown version id changes nothing
    let mut meta_cache_entries_sorted = sorted(vec![obj("d", &[(1, 100, false), (2, 200, false)])]);
    let got = meta_cache_entries_sorted.file_info_versions(&ListScope { host: env(), bucket: "bkt", prefix: "", delimiter: "" }, &vid(99)).await;
    assert_eq!(got.len(), 2);
}

#[tokio::test]
async fn an_undecodable_object_has_no_versions_to_list() {
    env();
    let mut bad = live("bad");
    bad.metadata.truncate(6);
    let mut meta_cache_entries_sorted = sorted(vec![live("a"), bad]);
    let got = meta_cache_entries_sorted.file_info_versions(&ListScope { host: env(), bucket: "bkt", prefix: "", delimiter: "" }, "").await;
    assert_eq!(got.iter().map(|item| item.name.as_str()).collect::<Vec<_>>(), ["a"]);
}

fn purge_pending(name: &str) -> MetaCacheEntry {
    obj_with_info(name, (1, 100, false), |info| {
        info.metadata.insert(s3lite_types::reloc::erasure::VERSION_PURGE_STATUS_KEY.to_string(), "PENDING".to_string());
    })
}

#[tokio::test]
async fn versions_that_wait_for_their_replicated_purge_are_not_listed() {
    env();
    let scope = ListScope { host: env(), bucket: "bkt", prefix: "", delimiter: "" };
    let mut flat = sorted(vec![live("a"), purge_pending("b"), live("c")]);
    assert_eq!(flat.file_infos(&scope).await.iter().map(|item| item.name.as_str()).collect::<Vec<_>>(), ["a", "c"]);
    let mut versions = sorted(vec![live("a"), purge_pending("b"), live("c")]);
    assert_eq!(versions.file_info_versions(&scope, "").await.iter().map(|item| item.name.as_str()).collect::<Vec<_>>(), ["a", "c"]);
}

#[tokio::test]
async fn an_entry_that_is_neither_an_object_nor_a_directory_is_not_listed() {
    env();
    let plain = MetaCacheEntry { name: "plain".to_string(), ..Default::default() };
    let mut meta_cache_entries_sorted = sorted(vec![live("a"), plain]);
    let got = meta_cache_entries_sorted.file_infos(&ListScope { host: env(), bucket: "bkt", prefix: "", delimiter: "" }).await;
    assert_eq!(got.iter().map(|item| item.name.as_str()).collect::<Vec<_>>(), ["a"]);
}

/// A host whose buckets are all versioned.
struct VersionedHost;

#[async_trait::async_trait]
impl s3lite_metacache::MetacacheHost for VersionedHost {
    async fn bucket_versioning(&self, _bucket: &str) -> Option<s3lite_bucket_rules::internal::bucket::versioning::Versioning> {
        Some(s3lite_bucket_rules::internal::bucket::versioning::Versioning { status: "Enabled".to_string(), ..Default::default() })
    }
}

#[tokio::test]
async fn the_versioning_of_the_bucket_decides_how_an_object_without_a_version_id_is_listed() {
    env();
    let without_id = || sorted(vec![obj_with_info("a", (1, 100, false), |info| info.version_id = String::new())]);
    let versioned = without_id().file_infos(&ListScope { host: &VersionedHost, bucket: "bkt", prefix: "", delimiter: "" }).await;
    assert_eq!(versioned[0].version_id, "null", "a versioned bucket names the version that has no id");
    let unversioned = without_id().file_infos(&ListScope { host: env(), bucket: "bkt", prefix: "", delimiter: "" }).await;
    assert_eq!(unversioned[0].version_id, "");
}
