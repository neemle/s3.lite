use super::*;
use crate::DefaultMetacacheHost;
use crate::cmd::listing_fixtures_tests::{directory, object, version, versions};
use s3lite_types::cmd::FileInfo;
use std::sync::Arc;

#[test]
fn entry_types_distinguish_real_directories_objects_and_walker_placeholders() {
    let mut plain = directory("photos/");
    let mut slash_object = object("photos/");
    let pending = MetaCacheEntry { name: "photos/pending/".into(), listing_set: Some(Arc::new(0_u8)), ..Default::default() };
    assert!(plain.is_dir() && !plain.is_object() && !plain.is_object_dir());
    assert!(!slash_object.is_dir() && slash_object.is_object() && slash_object.is_object_dir());
    assert!(!pending.is_dir() && pending.is_object() && pending.is_object_dir());
    assert!(!pending.has_prefix("pictures/"));
    for (name, inside) in [("first", true), ("photos/", true), ("photos/first", false)] {
        let entry = MetaCacheEntry { name: name.into(), ..Default::default() };
        assert_eq!(entry.is_in_dir("", "/"), inside);
    }
    for (name, inside) in [("photos/first", true), ("photos/folder/", true), ("photos/folder/first", false), ("other/first", false)] {
        let entry = MetaCacheEntry { name: name.into(), ..Default::default() };
        assert_eq!(entry.is_in_dir("photos/", "/"), inside);
    }
    assert!(plain.xlmeta().is_err());
    assert_eq!(plain.file_info("archives").unwrap().name, "photos/");
    assert_eq!(plain.file_info_versions("archives").unwrap().versions.len(), 1);
    assert_eq!(slash_object.all_file_info_versions("archives").unwrap().versions.len(), 1);
    assert_eq!(plain.matches(&mut slash_object, true), (MatchSide::This, false));
    assert_eq!(slash_object.matches(&mut plain, true), (MatchSide::Other, false));
    assert_eq!(plain.matches(&mut directory("photos/"), true), (MatchSide::This, true));
    assert_eq!(plain.matches(&mut object("photos/next"), true), (MatchSide::This, false));
    assert_eq!(object("photos/next").matches(&mut plain, true), (MatchSide::Other, false));
}

#[test]
fn decoded_objects_keep_the_same_latest_version_and_missing_metadata_is_reported() {
    let name = "photos/queued";
    let mut queued = versions(name, [version(name, 1, 100, false), version(name, 2, 200, true)]);
    assert!(queued.is_latest_deletemarker());
    assert!(!queued.is_all_free_versions());
    assert!(queued.file_info("archives").unwrap().deleted);
    assert_eq!(queued.xlmeta().unwrap().versions.len(), 2);
    assert!(queued.is_latest_deletemarker());
    assert!(!queued.is_all_free_versions());
    assert!(queued.file_info("archives").unwrap().deleted);
    assert_eq!(queued.file_info_versions("archives").unwrap().versions.len(), 2);

    let mut tip = versions(name, []);
    assert!(tip.xlmeta().unwrap().versions.is_empty());
    let no_version = tip.file_info("archives").unwrap();
    assert!(no_version.deleted && no_version.is_latest);
    let mut unavailable = MetaCacheEntry { name: name.into(), ..Default::default() };
    assert!(unavailable.xlmeta().is_err());
    assert!(!unavailable.is_latest_deletemarker() && !unavailable.is_all_free_versions());
    assert!(unavailable.file_info("archives").is_err());

    let mut damaged = queued.clone();
    damaged.cached = None;
    damaged.metadata.truncate(9);
    assert!(damaged.is_latest_deletemarker());
    assert!(damaged.is_all_free_versions());
    assert!(damaged.xlmeta().is_err());
    assert_eq!(damaged.matches(&mut queued, true), (MatchSide::This, false));
}

#[test]
fn sorted_cache_pages_interleave_distinct_keys_and_resume_at_the_requested_boundary() {
    let mut first = MetaCacheEntries(vec![object("s/late"), object("c/second"), directory("a/")]);
    assert!(!first.is_sorted());
    first.push(MetaCacheEntry::default());
    let (named, count) = first.first_found();
    assert_eq!((named.unwrap().name.as_str(), count), ("s/late", 3));
    first.pop();
    let mut page = first.sort();
    assert!(page.entries().is_sorted());
    let second = MetaCacheEntries(vec![directory("a/"), object("b/first"), object("c/third"), object("z/final")]).sort();
    let mut short = page.clone();
    short.merge(second.clone(), 2);
    assert_eq!(short.entries.names(), ["a/", "b/first"]);
    page.merge(second, -1);
    assert_eq!(page.entries.names(), ["a/", "b/first", "c/second", "c/third", "s/late", "z/final"]);
    page.forward_to("");
    page.forward_past("");
    page.filter_prefix("");
    let mut unpooled = page.clone();
    unpooled.forward_to("c/second");
    unpooled.forward_past("c/third");
    unpooled.truncate(1);
    assert_eq!(unpooled.entries.names(), ["s/late"]);
    page.reuse = true;
    page.forward_past("a/");
    page.filter_prefix("c/");
    page.truncate(10);
    assert_eq!(page.entries.names(), ["c/second", "c/third"]);
    page.truncate(1);
    assert_eq!(page.entries.names(), ["c/second"]);

    let key = "reports/name";
    let mut page = MetaCacheEntries(vec![object(key), object("reports/suffix")]).sort();
    let replacement = versions(key, [version(key, 1, 100, false), version(key, 2, 200, true)]);
    page.merge(MetaCacheEntries(vec![replacement]).sort(), 4);
    assert_eq!(page.entries.names(), [key, key, "reports/suffix"]);
    assert_ne!(page.entries[0].metadata, page.entries[1].metadata);
}

#[test]
fn resolving_replicas_requires_a_directory_or_object_quorum_and_merges_shared_versions() {
    let mut quorum = MetadataResolutionParams { obj_quorum: 2, dir_quorum: 2, strict: true, ..Default::default() };
    assert!(MetaCacheEntries::default().resolve(&mut quorum).0.is_none());
    let mut prefixes = MetaCacheEntries(vec![MetaCacheEntry::default(), directory("photos/"), directory("photos/")]);
    let (dir, agreed) = prefixes.resolve(&mut quorum);
    assert!(dir.unwrap().is_dir() && agreed);
    let mut short = MetaCacheEntries(vec![directory("photos/"), MetaCacheEntry::default()]);
    assert!(short.resolve(&mut quorum).0.is_none());
    let mut absent = MetaCacheEntries(vec![MetaCacheEntry::default()]);
    assert!(absent.resolve(&mut MetadataResolutionParams::default()).0.is_none());

    let name = "photos/report";
    let mut damaged = object(name);
    damaged.metadata.truncate(8);
    let mut copies = MetaCacheEntries(vec![object(name), object(name), damaged]);
    let (object, agreed) = copies.resolve(&mut quorum);
    assert!(agreed);
    assert_eq!(object.unwrap().name, name);
    let older = version(name, 1, 100, false);
    let mut differing = MetaCacheEntries(vec![
        versions(name, [older.clone(), version(name, 2, 150, false)]),
        versions(name, [older.clone(), version(name, 3, 200, true)]),
    ]);
    let (common, agreed) = differing.resolve(&mut quorum);
    assert!(agreed);
    let versions = common.unwrap().file_info_versions("archives").unwrap().versions;
    assert_eq!(versions.len(), 1);
    assert_eq!(versions[0].version_id, older.version_id);
    let mut conflict = MetaCacheEntries(vec![versions_entry(name, version(name, 4, 300, false)), versions_entry(name, version(name, 5, 400, false))]);
    let (common, agreed) = conflict.resolve(&mut quorum);
    assert!(common.is_none() && !agreed);
}

fn versions_entry(name: &str, single: FileInfo) -> MetaCacheEntry {
    versions(name, [single])
}

#[test]
fn replicas_with_older_erasure_headers_or_a_later_version_choose_the_correct_copy() {
    let name = "photos/replicated";
    let mut modern = object(name);
    let mut historical = modern.clone();
    let old_header = &mut historical.xlmeta().unwrap().versions[0].header;
    assert!(old_header.has_ec());
    old_header.ec_m = 0;
    old_header.ec_n = 0;
    assert_eq!(modern.matches(&mut historical, true), (MatchSide::This, true));

    let mut newer = versions_entry(name, version(name, 1, 250, false));
    assert_eq!(modern.matches(&mut newer, false), (MatchSide::Other, true));
    assert_eq!(newer.matches(&mut modern, false), (MatchSide::This, true));
    assert_eq!(modern.matches(&mut newer, true), (MatchSide::Other, false));
    let mut relaxed = MetadataResolutionParams { obj_quorum: 2, strict: false, ..Default::default() };
    let mut entries = MetaCacheEntries(vec![newer.clone(), modern.clone()]);
    let (resolved, agreed) = entries.resolve(&mut relaxed);
    assert!(agreed);
    assert_eq!(resolved.unwrap().file_info("archives").unwrap().mod_time.timestamp(), 250);

    let mut extra_old = versions(name, [version(name, 1, 100, false), version(name, 2, 150, false)]);
    assert_eq!(extra_old.matches(&mut newer, true), (MatchSide::Other, false));
    assert_eq!(newer.matches(&mut extra_old, true), (MatchSide::This, false));
    let mut extra_current = versions(name, [version(name, 1, 250, false), version(name, 2, 150, false)]);
    assert_eq!(extra_current.matches(&mut newer, true), (MatchSide::This, false));
    assert_eq!(newer.matches(&mut extra_current, true), (MatchSide::Other, false));

    let mut incremental = versions(name, [version(name, 3, 250, false), version(name, 4, 60, false)]);
    let mut other = versions(name, [version(name, 3, 200, false), version(name, 5, 60, false)]);
    assert_eq!(incremental.matches(&mut other, false), (MatchSide::This, false));
}

#[test]
fn nonindexed_metadata_from_a_legacy_drive_is_checked_before_deciding_visibility() {
    let old = include_bytes!("../../../../../tests/fixtures/reference_golden/cmd/testdata/xl.meta");
    let mut cache = MetaCacheEntry { name: "historical".into(), metadata: old.to_vec(), ..Default::default() };
    assert!(s3lite_types::cmd::is_indexed_meta_v2(old).unwrap().0.is_none());
    let mut inspected = cache.clone();
    let metadata = inspected.xlmeta().unwrap();
    let deleted = metadata.is_latest_delete_marker();
    let free = metadata.versions.iter().all(|entry| entry.header.free_version());
    assert_eq!(cache.clone().is_latest_deletemarker(), deleted);
    assert_eq!(cache.is_all_free_versions(), free);

    let mut broken = MetaCacheEntry { name: "historical".into(), metadata: old[..9].to_vec(), ..Default::default() };
    assert!(broken.is_latest_deletemarker());
    assert!(broken.is_all_free_versions());
}

struct VersionedHost;

#[async_trait::async_trait]
impl crate::MetacacheHost for VersionedHost {
    async fn bucket_versioning(&self, bucket: &str) -> Option<crate::internal::bucket::versioning::Versioning> {
        assert_eq!(bucket, "archives");
        Some(crate::internal::bucket::versioning::Versioning {
            status: "Enabled".into(), ..Default::default()
        })
    }
}

#[tokio::test]
async fn versioning_configuration_controls_the_version_id_of_a_null_version() {
    let name = "archive/old";
    let mut old = version(name, 1, 100, false);
    old.version_id.clear();
    let mut sorted = MetaCacheEntries(vec![versions_entry(name, old)]).sort();
    let host = VersionedHost;
    let scope = ListScope { host: &host, bucket: "archives", prefix: "archive/", delimiter: "" };
    let versioned = sorted.file_infos(&scope).await;
    assert_eq!(versioned[0].version_id, "null");
    let unversioned = sorted.file_infos(&ListScope { host: &DefaultMetacacheHost, ..scope }).await;
    assert!(unversioned[0].version_id.is_empty());
}

#[tokio::test]
async fn delimiter_listing_emits_one_prefix_and_stops_applying_a_version_marker_after_its_object() {
    let name = "photos/front";
    let oldest = version(name, 1, 100, false);
    let next = version(name, 2, 200, false);
    let newest = version(name, 3, 300, false);
    let mut bad = object("photos/mangled");
    bad.metadata.truncate(8);
    let purged_name = "photos/purging";
    let mut purging = version(purged_name, 1, 250, true);
    purging.replication_state.version_purge_status_internal = "arn=PENDING;".into();
    let mut sorted = MetaCacheEntries(vec![
        MetaCacheEntry::default(), directory("photos/"), directory("photos/dark/"), object("photos/dark/nested"),
        versions(name, [oldest.clone(), next.clone(), newest]), bad, versions_entry(purged_name, purging), object("photos/rear"),
    ]).sort();
    let host = DefaultMetacacheHost;
    let scope = ListScope { host: &host, bucket: "archives", prefix: "photos/", delimiter: "/" };
    let objects = sorted.file_infos(&scope).await;
    assert_eq!(objects.iter().map(|entry| entry.name.as_str()).collect::<Vec<_>>(), ["photos/dark/", "photos/front", "photos/rear"]);
    assert!(objects[0].is_dir);
    let objects = sorted.file_info_versions(&scope, &next.version_id).await;
    assert_eq!(objects.iter().map(|entry| entry.name.as_str()).collect::<Vec<_>>(), ["photos/dark/", "photos/front", "photos/rear"]);
    assert_eq!(objects[1].version_id, oldest.version_id);
    let objects = sorted.file_info_versions(&ListScope { delimiter: "", ..scope }, "missing-version").await;
    assert!(!objects.iter().any(|entry| entry.is_dir));
    assert_eq!(objects.iter().filter(|entry| entry.name == name).count(), 3);
}
