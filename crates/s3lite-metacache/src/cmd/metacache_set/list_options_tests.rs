use super::*;
use crate::cmd::{MetaCacheEntry, Metacache, MetacacheBlock};
use crate::cmd::listing_fixtures_tests::{directory, object, reader, stream, version, versions};
use crate::cmd::metacache_stream::expired_remote_object;
use crate::{BucketListingMeta, MetacacheHost, MetacachePeer, MetacachePeerRef};
use s3lite_ctx::Ctx;
use s3lite_types::cmd::FileInfo;
use s3lite_types::cmd::storage_errors::StorageError;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Default)]
struct ListingHost(Mutex<Vec<String>>);

#[async_trait::async_trait]
impl MetacacheHost for ListingHost {
    fn debug_log(&self) -> bool { true }

    async fn bucket_listing_meta(&self, _context: &Ctx, bucket: &str) -> BucketListingMeta {
        assert_eq!(bucket, "archives");
        BucketListingMeta { lifecycle: Some(Arc::new(Default::default())), ..Default::default() }
    }

    fn trigger_expiry_and_repl(&self, _context: &Ctx, _listing: &ListPathOptions, entry: &mut MetaCacheEntry) -> bool {
        self.0.lock().unwrap().push(entry.name.clone());
        entry.name.ends_with("obsolete")
    }
}

#[tokio::test]
async fn listing_constraints_run_before_bucket_lifecycle_and_preserve_a_resume_marker() {
    let context = Ctx::background();
    let host = Arc::new(ListingHost::default());
    let mut request = ListPathOptions {
        bucket: "archives".into(), host: Some(host.clone()), id: "rollup".into(), prefix: "y/".into(),
        base_dir: "y/".into(), marker: "y/b/".into(), separator: "/".into(), limit: 2,
        include_directories: true, recursive: false, ..Default::default()
    };
    request.debugf("working on %s", &[&request.bucket]);
    request.set_bucket_meta(&context).await;
    assert!(request.lifecycle.is_some());
    assert_eq!(request.object_path(3), format!("{}/block-3.s2", metacache_prefix_for_id("archives", "rollup")));
    assert!(request.should_skip(&context, &mut directory("x/")));
    assert!(request.should_skip(&context, &mut directory("y/a/")));
    assert!(request.should_skip(&context, &mut directory("y/b/deep/")));
    assert!(request.should_skip(&context, &mut directory("y/")));
    assert!(host.0.lock().unwrap().is_empty());
    assert!(!request.should_skip(&context, &mut directory("y/b/")));
    assert_eq!(*host.0.lock().unwrap(), ["y/b/"]);
    assert!(request.should_skip(&context, &mut object("y/obsolete")));

    let (send, recv) = tokio::sync::mpsc::channel(8);
    for name in ["y/a/", "y/b/", "y/c/deep/", "y/d/", "y/e/deep/", "y/f/", "y/g/"] {
        send.send(directory(name)).await.ok().unwrap();
    }
    drop(send);
    let gather = request.gather_results(&context, recv);
    let (listed, error) = gather().await;
    let names: Vec<_> = listed.entries.0.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names, ["y/b/", "y/d/"]);
    assert_eq!(listed.last_skipped_entry, "y/c/deep/");
    assert!(error.is_none());

    let (send, recv) = tokio::sync::mpsc::channel(2);
    send.send(directory("y/b/")).await.ok().unwrap();
    drop(send);
    let (listed, error) = request.gather_results(&context, recv)().await;
    assert_eq!(listed.len(), 1);
    assert!(error.as_ref().is_some_and(s3lite_errkit::is_stream_end));
}

#[test]
fn walking_a_prefix_hides_deleted_keys_and_applies_lifecycle_and_replication_only_when_configured() {
    let context = Ctx::background();
    let mut ordinary = ListPathOptions { prefix: "year/".into(), recursive: true, ..Default::default() };
    let gone = |name| versions(name, [version(name, 2, 200, true)]);
    ordinary.debugf("working on %s", &[&ordinary.prefix]);
    assert!(ordinary.should_skip(&context, &mut directory("year/subdir/")));
    assert!(ordinary.should_skip(&context, &mut gone("year/deleted-folder/")));
    assert!(!ordinary.should_skip(&context, &mut object("year/live-folder/")));
    assert!(ordinary.should_skip(&context, &mut gone("year/deleted")));
    assert!(ordinary.should_skip(&context, &mut object("another/year")));
    assert!(!ordinary.should_skip(&context, &mut object("year/live")));
    ordinary.include_directories = true;
    assert!(!ordinary.should_skip(&context, &mut gone("year/deleted-folder/")));
    ordinary.separator = "/".into();
    assert!(ordinary.should_skip(&context, &mut directory("year/")));
    ordinary.separator.clear();
    assert!(!ordinary.should_skip(&context, &mut directory("year/")));

    let host = Arc::new(ListingHost::default());
    let versioned = ListPathOptions {
        host: Some(host.clone()), versioned: true, incl_deleted: true, include_directories: false,
        replication: s3lite_types::reloc::usage_cache::ReplicationConfig { config: Some(Default::default()), ..Default::default() },
        ..ordinary
    };
    assert!(!versioned.should_skip(&context, &mut gone("year/deleted-folder/")));
    assert!(!versioned.should_skip(&context, &mut gone("year/deleted")));
    assert!(versioned.should_skip(&context, &mut expired_remote_object("year/purged")));
    assert!(versioned.should_skip(&context, &mut object("year/obsolete")));
    assert_eq!(*host.0.lock().unwrap(), ["year/deleted-folder/", "year/deleted", "year/obsolete"]);
    let including_dirs = ListPathOptions { include_directories: true, ..versioned };
    assert!(!including_dirs.should_skip(&context, &mut directory("year/empty/")));
}

#[tokio::test]
async fn a_nonrecursive_cached_page_keeps_directory_names_and_reports_a_real_end_of_stream() {
    let deleted = |name| versions(name, [version(name, 2, 200, true)]);
    let stored = stream(vec![
        object("archive-live/"), directory("archive/"), deleted("folder-marker/"),
        deleted("not-current"), object("plain"),
    ]).await;
    let options = ListPathOptions { separator: "/".into(), include_directories: true, limit: 10, ..Default::default() };
    let (page, error) = reader(stored.clone()).filter(options.clone());
    assert_eq!(page.entries.names(), ["archive-live/", "archive/", "folder-marker/", "plain"]);
    assert!(error.as_ref().is_some_and(s3lite_errkit::is_stream_end));
    let object_only = ListPathOptions { include_directories: false, limit: 1, marker: "plain".into(), ..options };
    let (page, error) = reader(stored).filter(object_only);
    assert_eq!(page.entries.names(), ["plain"]);
    assert!(error.as_ref().is_some_and(s3lite_errkit::is_stream_end));
}

#[tokio::test]
async fn collection_finishes_when_the_stream_disappears_or_the_request_has_ended() {
    let context = Ctx::background();
    let done = Arc::new(AtomicBool::new(false));
    let (requested, waiting) = tokio::sync::oneshot::channel();
    drop(requested);
    let (_, error) = super::metacache_list::await_results(context.clone(), waiting, done.clone()).await;
    assert!(s3lite_errkit::has(&error.unwrap(), &s3lite_ctx::CtxError::Canceled));
    assert!(!done.load(Ordering::SeqCst));

    let request = ListPathOptions { prefix: "years/".into(), include_directories: true, recursive: true, ..Default::default() };
    let (send, receive) = tokio::sync::mpsc::channel(2);
    send.try_send(directory("outside/")).ok().unwrap();
    send.try_send(directory("years/old/")).ok().unwrap();
    drop(send);
    let (listed, status) = request.gather_results(&context, receive)().await;
    assert_eq!(listed.entries.names(), ["years/old/"]);
    assert!(listed.last_skipped_entry.is_empty());
    assert!(status.as_ref().is_some_and(s3lite_errkit::is_stream_end));

    context.cancel();
    let (requested, waiting) = tokio::sync::oneshot::channel();
    let (_, error) = super::metacache_list::await_results(context.clone(), waiting, done.clone()).await;
    assert!(error.is_some());
    assert!(done.load(Ordering::SeqCst));
    let (send, receive) = tokio::sync::mpsc::channel(2);
    send.try_send(directory("years/recent/")).ok().unwrap();
    send.try_send(directory("years/current/")).ok().unwrap();
    drop(send);
    request.clone().collect_results(context.clone(), receive, requested, done).await;

    let (send, receive) = tokio::sync::mpsc::channel(1);
    drop(send);
    let (requested, waiting) = tokio::sync::oneshot::channel();
    request.collect_results(context, receive, requested, Arc::new(AtomicBool::new(false))).await;
    assert!(waiting.await.is_err());
}

#[tokio::test]
async fn reading_cached_children_and_versions_obeys_the_same_listing_constraints() {
    let deleted = |name| versions(name, [version(name, 1, 100, false), version(name, 2, 200, true)]);
    let entries = vec![
        directory("photos/"), directory("photos/archive/"), object("photos/archive/print"),
        deleted("photos/removed"), object("photos/retained"), object("photos/zipped"), object("scripts/tool"),
    ];
    let raw = stream(entries).await;
    let request = ListPathOptions { prefix: "photos/".into(), separator: "/".into(), limit: 10, ..Default::default() };
    let (children, status) = reader(raw.clone()).filter(request.clone());
    assert_eq!(children.entries.0.iter().map(|entry| entry.name.as_str()).collect::<Vec<_>>(), ["photos/retained", "photos/zipped"]);
    assert!(status.as_ref().is_some_and(s3lite_errkit::is_stream_end));

    let versions = ListPathOptions { recursive: true, incl_deleted: true, versioned: true, marker: "photos/removed".into(), ..request.clone() };
    let (children, status) = reader(raw.clone()).filter(versions);
    assert_eq!(children.entries.0.iter().map(|entry| entry.name.as_str()).collect::<Vec<_>>(), ["photos/removed", "photos/retained", "photos/zipped"]);
    assert!(status.as_ref().is_some_and(s3lite_errkit::is_stream_end));

    let first_child = ListPathOptions { limit: 1, ..request.clone() };
    let (children, status) = reader(raw.clone()).filter(first_child);
    assert_eq!(children.entries.0[0].name, "photos/retained");
    assert!(status.is_none());

    for request in [ListPathOptions { prefix: "zz/".into(), ..request.clone() }, ListPathOptions { marker: "zz".into(), ..request }] {
        let (children, status) = reader(raw.clone()).filter(request);
        assert!(children.entries.0.is_empty());
        assert!(status.as_ref().is_some_and(s3lite_errkit::is_stream_end));
    }
}

#[tokio::test]
async fn cancelling_a_listing_unblocks_its_waiter_while_the_walker_still_owns_the_sender() {
    let context = Ctx::background();
    let request = ListPathOptions::default();
    let (send, recv) = tokio::sync::mpsc::channel(2);
    let gather = request.gather_results(&context, recv);
    context.cancel();
    let (listed, error) = gather().await;
    assert!(listed.entries.0.is_empty());
    assert!(s3lite_errkit::has(&error.unwrap(), &s3lite_ctx::CtxError::Canceled));
    send.send(directory("after-cancel/")).await.ok().unwrap();
    drop(send);
}

#[test]
fn first_block_lookup_distinguishes_a_pending_index_an_empty_scan_and_end_of_stream() {
    let host = Arc::new(ListingHost::default());
    let block = |number: i32, first: &str, last: &str, end| MetacacheBlock {
        n: number, first: first.into(), last: last.into(), eos: end, ..Default::default()
    };
    let headers = [block(0, "alpha", "delta", false), block(1, "folder/a", "folder/y", false)];
    let mut file = FileInfo { metadata: headers.iter().flat_map(MetacacheBlock::header_kv).collect(), ..Default::default() };
    let find = |prefix: &str, marker: &str, stored: &FileInfo| {
        ListPathOptions { prefix: prefix.into(), marker: marker.into(), host: Some(host.clone()), ..Default::default() }
            .find_first_part(stored)
    };
    assert!(matches!(find("", "", &file), (0, None)));
    assert!(matches!(find("a", "", &file), (0, None)));
    assert!(matches!(find("a", "folder/n", &file), (1, None)));
    assert!(matches!(find("folder/", "", &file), (1, None)));

    let (index, error) = find("year/", "", &file);
    assert_eq!(index, -1);
    assert!(s3lite_errkit::is_unexpected_eof(&error.unwrap()));
    file.metadata.extend(block(2, "pictures/first", "pictures/last", true).header_kv());
    let (index, error) = find("year/", "", &file);
    assert_eq!(index, -3);
    assert!(s3lite_errkit::is_stream_end(&error.unwrap()));

    let mut empty = FileInfo { metadata: block(0, "", "", true).header_kv(), ..Default::default() };
    let (index, error) = find("year/", "", &empty);
    assert_eq!(index, 0);
    assert!(s3lite_errkit::has(&error.unwrap(), &StorageError::FileNotFound));
    let partial_index = FileInfo { metadata: block(0, "", "year/known-last", true).header_kv(), ..Default::default() };
    assert!(matches!(find("year/known-first", "", &partial_index), (0, None)));
    let header = empty.metadata.values_mut().next().unwrap();
    *header = "truncated-index".into();
    let (index, error) = find("year/", "", &empty);
    assert_eq!(index, -1);
    assert!(s3lite_errkit::is_unexpected_eof(&error.unwrap()));
    assert!(get_metacache_block_info(&empty, 0).is_err());
    assert!(s3lite_errkit::is_unexpected_eof(&get_metacache_block_info(&empty, 1).err().unwrap()));
}

#[test]
fn the_drive_filter_contains_only_the_leaf_component_under_the_base() {
    let mut request = ListPathOptions { prefix: "year/".into(), base_dir: "year/".into(), ..Default::default() };
    request.set_filter();
    assert!(request.filter_prefix.is_empty());
    request.prefix = "year/april".into();
    request.set_filter();
    assert_eq!(request.filter_prefix, "april");
    request.prefix = "year/april/part".into();
    request.set_filter();
    assert!(request.filter_prefix.is_empty());
    request.base_dir = "other/year/".into();
    request.set_filter();
    assert!(request.filter_prefix.is_empty());
    request.base_dir = "year/".into();
    request.prefix = "year//april/".into();
    request.set_filter();
    assert_eq!(request.filter_prefix, "april");
}

struct CompletedPeer;

#[async_trait::async_trait]
impl MetacachePeer for CompletedPeer {
    async fn update_metacache_listing(&self, _context: &Ctx, cache: Metacache) -> anyhow::Result<Metacache> {
        assert_eq!(cache.id, "archives-listing");
        Ok(cache)
    }

    async fn get_metacache_listing(&self, _context: &Ctx, _options: ListPathOptions) -> anyhow::Result<Metacache> {
        panic!("reporting cache progress must use an update")
    }
}

#[tokio::test]
async fn a_cache_progress_report_goes_to_the_owner_of_the_scan() {
    let listing = ListPathOptions { id: "archives-listing".into(), ..Default::default() };
    let owner: MetacachePeerRef = Arc::new(CompletedPeer);
    assert_eq!(listing.update_metacache_listing(listing.new_metacache(), &owner).await.unwrap().id, "archives-listing");
}
