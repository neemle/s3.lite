use crate::common::*;
use s3lite_metacache::cmd::*;
use s3lite_ctx::Ctx;
use s3lite_types::cmd::FileInfo;
use std::sync::Arc;

pub(super) fn skip(list_path_options: &ListPathOptions, mut meta_cache_entry: MetaCacheEntry) -> bool {
    env();
    list_path_options.should_skip(&ctx(), &mut meta_cache_entry)
}

#[test]
fn base_dir_is_the_directory_part_of_a_prefix_with_a_trailing_slash() {
    let table = [("", ""), ("obj", ""), ("/", ""), ("a/", "a/"), ("a/b/obj", "a/b/"), ("a/b/", "a/b/"), ("a/b", "a/")];
    for (prefix, want) in table {
        assert_eq!(base_dir_from_prefix(prefix), want, "prefix {prefix:?}");
    }
}

#[test]
fn the_filter_prefix_is_the_part_of_the_prefix_below_the_base_dir() {
    let table = [
        // (prefix, base dir, filter prefix)
        ("a/b/obj", "a/b/", "obj"),
        ("a/b/", "a/b/", ""),
        ("pre", "", "pre"),
        ("a/b/c/d", "a/", ""), // a slash left in the filter cannot be a prefix filter: no filter
        ("a/x", "a/", "x"),
    ];
    for (prefix, base, want) in table {
        let mut list_path_options = opts("b");
        list_path_options.prefix = prefix.to_string();
        list_path_options.base_dir = base.to_string();
        list_path_options.set_filter();
        assert_eq!(list_path_options.filter_prefix, want, "prefix {prefix:?} base {base:?}");
    }
}

#[test]
fn cache_blocks_live_below_the_bucket_cache_prefix_of_their_id() {
    assert_eq!(METACACHE_PREFIX, ".metacache");
    assert_eq!(metacache_prefix_for_id("bkt", "id1"), "buckets/bkt/.metacache/id1");
    let mut list_path_options = opts("bkt");
    list_path_options.id = "id1".to_string();
    assert_eq!(list_path_options.object_path(0), "buckets/bkt/.metacache/id1/block-0.s2");
    assert_eq!(list_path_options.object_path(12), "buckets/bkt/.metacache/id1/block-12.s2");
}

#[test]
fn a_new_cache_copies_the_listing_identity_and_starts_scanning() {
    let mut list_path_options = opts("bkt");
    list_path_options.id = "id9".to_string();
    list_path_options.base_dir = "a/".to_string();
    list_path_options.filter_prefix = "f".to_string();
    list_path_options.recursive = false;
    let metacache = list_path_options.new_metacache();
    assert_eq!((metacache.id.as_str(), metacache.bucket.as_str(), metacache.root.as_str(), metacache.filter.as_str()), ("id9", "bkt", "a/", "f"));
    assert!(!metacache.recursive);
    assert_eq!(metacache.status, SCAN_STATE_STARTED);
    assert_eq!(metacache.data_version, METACACHE_STREAM_VERSION);
    assert!(metacache.ended.is_zero(), "a running cache has not ended");
    assert!(!metacache.started.is_zero() && !metacache.last_handout.is_zero() && !metacache.last_update.is_zero());
    assert_eq!(metacache.error, "");
}

#[test]
fn directories_are_dropped_unless_requested() {
    let mut list_path_options = opts("b");
    assert!(skip(&list_path_options, dir("a/")), "directories are skipped by default");
    list_path_options.include_directories = true;
    assert!(!skip(&list_path_options, dir("a/")));
    assert!(!skip(&list_path_options, live("a")));
}

#[test]
fn entries_before_the_marker_or_outside_the_prefix_are_dropped() {
    let mut list_path_options = opts("b");
    list_path_options.marker = "m".to_string();
    assert!(skip(&list_path_options, live("a")), "before the marker");
    assert!(!skip(&list_path_options, live("m")), "the marker itself is kept: the response starts at the first entry >= marker");
    assert!(!skip(&list_path_options, live("z")));
    let mut other_list_path_options = opts("b");
    other_list_path_options.prefix = "photos/".to_string();
    assert!(skip(&other_list_path_options, live("docs/a")));
    assert!(!skip(&other_list_path_options, live("photos/a")));
}

#[test]
fn a_delimiter_collapses_directories_that_have_no_separator_below_the_prefix() {
    let mut list_path_options = opts("b");
    list_path_options.include_directories = true;
    list_path_options.separator = "/".to_string();
    list_path_options.prefix = "a/".to_string();
    assert!(skip(&list_path_options, dir("a/")), "the prefix directory itself has nothing below it");
    assert!(!skip(&list_path_options, dir("a/b/")), "a child directory is a common prefix");
}

#[test]
fn a_non_recursive_listing_keeps_only_direct_children() {
    let mut list_path_options = opts("b");
    list_path_options.recursive = false;
    list_path_options.separator = "/".to_string();
    list_path_options.prefix = "a/".to_string();
    list_path_options.include_directories = true;
    assert!(!skip(&list_path_options, live("a/x")));
    assert!(skip(&list_path_options, live("a/b/x")), "two levels down");
    assert!(!skip(&list_path_options, dir("a/b/")), "the directory of the next level is the common prefix");
    let mut root = opts("b");
    root.recursive = false;
    root.separator = "/".to_string();
    assert!(!skip(&root, live("top")));
    assert!(skip(&root, live("d/top")));
}

#[test]
fn delete_markers_are_hidden_unless_deleted_entries_are_included() {
    let mut list_path_options = opts("b");
    assert!(skip(&list_path_options, deleted("gone")), "latest version is a delete marker");
    assert!(!skip(&list_path_options, live("here")));
    list_path_options.incl_deleted = true;
    assert!(!skip(&list_path_options, deleted("gone")));
}

#[test]
fn an_unreadable_xl_meta_is_never_listed() {
    // v2 metadata that cannot be loaded answers true to isLatestDeletemarker (hidden from plain listings) and to
    // isAllFreeVersions (hidden when deleted entries are included): it is skipped either way.
    let mut bad = xl_bytes("bad", &[(1, 100, false)]);
    let n = bad.len();
    bad.truncate(n / 2);
    let broken = MetaCacheEntry { name: "bad".to_string(), metadata: bad, ..Default::default() };
    let mut list_path_options = opts("b");
    assert!(skip(&list_path_options, broken.clone()));
    list_path_options.incl_deleted = true;
    assert!(skip(&list_path_options, broken), "skipped as an all-free-versions entry instead");
}

#[test]
fn a_lifecycle_or_replication_config_asks_the_env_whether_to_skip() {
    // A host of its own: the call log of the shared one is appended to by every parallel test that sets a lifecycle.
    let entry = Arc::new(FakeEnv::default());
    entry.skip_names.lock().unwrap().insert("expired".to_string());

    let mut plain = opts("b");
    plain.host = Some(entry.clone());
    assert!(!skip(&plain, live("expired")), "no lifecycle: the hook is not consulted");
    assert!(entry.trigger_calls.lock().unwrap().is_empty());

    let mut list_path_options = opts("b");
    list_path_options.host = Some(entry.clone());
    list_path_options.lifecycle = Some(Arc::new(Default::default()));
    assert!(skip(&list_path_options, live("expired")), "the hook said: expired");
    assert!(!skip(&list_path_options, live("fresh")));
    assert_eq!(*entry.trigger_calls.lock().unwrap(), vec!["expired".to_string(), "fresh".to_string()]);
}

#[test]
fn a_panicking_env_hook_unwinds_to_the_caller_and_leaves_the_options_usable() {
    let mut list_path_options = opts("b");
    list_path_options.lifecycle = Some(Arc::new(Default::default()));
    let outcome = s3lite_testkit::catch_panic(|| skip(&list_path_options, live("panic-entry")));
    assert!(outcome.unwrap_err().contains("expiry hook panicked"));
    // nothing was poisoned: the same options keep filtering
    assert!(!skip(&list_path_options, live("after")));
    assert!(skip(&list_path_options, deleted("after-deleted")));
}

#[tokio::test]
async fn bucket_metadata_comes_from_the_env_once_per_call() {
    let fake_env = env();
    let before = fake_env.meta_calls.load(std::sync::atomic::Ordering::SeqCst);
    let mut list_path_options = opts("b");
    list_path_options.lifecycle = Some(Arc::new(Default::default()));
    list_path_options.set_bucket_meta(&ctx()).await;
    assert!(fake_env.meta_calls.load(std::sync::atomic::Ordering::SeqCst) > before);
    assert!(list_path_options.lifecycle.is_none(), "the env had no lifecycle: the stale one is replaced");
    assert!(list_path_options.versioning.is_none());
    assert!(list_path_options.replication.config.is_none());
}

pub(super) async fn gather(list_path_options: &ListPathOptions, entries: Vec<MetaCacheEntry>) -> (MetaCacheEntriesSorted, Option<anyhow::Error>) {
    env();
    let (sender, receiver) = tokio::sync::mpsc::channel(64);
    let f = list_path_options.gather_results(&ctx(), receiver);
    for entry in entries {
        sender.send(entry).await.unwrap();
    }
    drop(sender);
    f().await
}

#[tokio::test]
async fn gather_returns_every_kept_entry_and_eof_when_the_input_ends_before_the_limit() {
    let mut list_path_options = opts("b");
    list_path_options.limit = 10;
    let (res, error) = gather(&list_path_options, vec![live("a"), deleted("b"), live("c")]).await;
    assert_eq!(names(&res.entries), ["a", "c"], "the delete marker is filtered");
    assert!(is_eof(&error.expect("EOF marks that the listing is complete")));
}

#[tokio::test]
async fn gather_stops_at_the_limit_without_eof_when_more_entries_follow() {
    let mut list_path_options = opts("b");
    list_path_options.limit = 2;
    let (res, error) = gather(&list_path_options, vec![live("a"), live("b"), live("c"), live("d")]).await;
    assert_eq!(names(&res.entries), ["a", "b"]);
    assert!(error.is_none(), "more results exist: not EOF");
}

#[tokio::test]
async fn gather_with_exactly_the_limit_still_reports_eof() {
    let mut list_path_options = opts("b");
    list_path_options.limit = 2;
    let (res, error) = gather(&list_path_options, vec![live("a"), live("b")]).await;
    assert_eq!(names(&res.entries), ["a", "b"]);
    assert!(is_eof(&error.unwrap()), "nothing follows the limit");
}

#[tokio::test]
async fn gather_with_a_canceled_context_returns_the_cancellation() {
    env();
    let list_path_options = opts("b");
    let context = Ctx::background().child();
    let (sender, receiver) = tokio::sync::mpsc::channel(4);
    let f = list_path_options.gather_results(&context, receiver);
    context.cancel();
    let (res, error) = f().await;
    assert!(res.entries.is_empty());
    assert!(error.is_some(), "a canceled listing reports the context error");
    drop(sender);
}

pub(super) fn block_fi(blocks: &[(&str, &str, bool)]) -> FileInfo {
    let mut file_info = FileInfo::default();
    for (i, (first, last, eos)) in blocks.iter().enumerate() {
        let metacache_block = MetacacheBlock { n: i as i32, first: first.to_string(), last: last.to_string(), eos: *eos, ..Default::default() };
        file_info.metadata.extend(metacache_block.header_kv());
    }
    file_info
}

#[test]
fn the_first_part_is_the_block_whose_range_reaches_the_marker() {
    let file_info = block_fi(&[("a", "f", false), ("g", "m", false), ("n", "z", true)]);
    let mut list_path_options = opts("b");
    assert_eq!(list_path_options.find_first_part(&file_info).0, 0, "no marker or prefix: start at block 0");
    list_path_options.marker = "h".to_string();
    let (n, error) = list_path_options.find_first_part(&file_info);
    assert_eq!((n, error.is_none()), (1, true), "block 1 spans g..m");
    list_path_options.marker = "g".to_string();
    assert_eq!(list_path_options.find_first_part(&file_info).0, 1);
    list_path_options.marker = String::new();
    list_path_options.prefix = "n".to_string();
    assert_eq!(list_path_options.find_first_part(&file_info).0, 2, "without a marker the prefix is searched");
}
