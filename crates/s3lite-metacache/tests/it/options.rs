//! `listPathOptions`: which entries a listing keeps (prefix, delimiter, marker, deleted, recursion), the cache key paths,
//! `gatherResults` limits and the block index lookups.
use anyhow::anyhow;
use crate::common::{DebugHost, FakeEnv, ctx, deleted, dir, env, file_info, is_eof, live, names, opts, xl_bytes};
use s3lite_metacache::cmd::{
    METACACHE_STREAM_VERSION, MetaCacheEntriesSorted, MetaCacheEntry, MetacacheBlock, metacache,
};
use s3lite_metacache::cmd::metacache::{SCAN_STATE_STARTED, base_dir_from_prefix};
use s3lite_metacache::cmd::metacache_set::{
    ListPathOptions, METACACHE_PREFIX, get_metacache_block_info, metacache_prefix_for_id,
};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_ctx::Ctx;
use s3lite_types::cmd::FileInfo;
use std::sync::Arc;

fn skip(list_path_options: &ListPathOptions, mut meta_cache_entry: MetaCacheEntry) -> bool {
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

async fn gather(list_path_options: &ListPathOptions, entries: Vec<MetaCacheEntry>) -> (MetaCacheEntriesSorted, Option<anyhow::Error>) {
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

fn block_fi(blocks: &[(&str, &str, bool)]) -> FileInfo {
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

#[test]
fn a_marker_beyond_the_last_block_is_eof_and_a_missing_block_is_unexpected_eof() {
    let file_info = block_fi(&[("a", "f", false), ("g", "m", true)]);
    let mut list_path_options = opts("b");
    list_path_options.marker = "zz".to_string();
    let (_, error) = list_path_options.find_first_part(&file_info);
    assert!(is_eof(&error.unwrap()), "past the end of the stream");

    // the block that would hold the marker has not been written yet
    let partial = block_fi(&[("a", "f", false)]);
    let (n, error) = list_path_options.find_first_part(&partial);
    assert_eq!(n, -1);
    assert!(format!("{:#}", error.unwrap()).contains("unexpected EOF"));
}

#[test]
fn an_empty_end_of_stream_block_means_the_listing_found_nothing() {
    let file_info = block_fi(&[("", "", true)]);
    let mut list_path_options = opts("b");
    list_path_options.marker = "a".to_string();
    let (n, error) = list_path_options.find_first_part(&file_info);
    assert_eq!(n, 0);
    assert!(error.is_some(), "file not found");
}

#[test]
fn block_info_is_read_back_from_the_metadata_key_of_its_number() {
    let file_info = block_fi(&[("a", "f", false), ("g", "m", true)]);
    let metacache_block_info = get_metacache_block_info(&file_info, 1).unwrap();
    assert_eq!((metacache_block_info.first.as_str(), metacache_block_info.last.as_str(), metacache_block_info.eos), ("g", "m", true));
    let missing = get_metacache_block_info(&file_info, 2);
    assert!(format!("{:#}", missing.err().unwrap()).contains("unexpected EOF"));
    let mut bad = FileInfo::default();
    bad.metadata.insert("x-s3lite-internal--metacache-part-0".to_string(), "not json".to_string());
    assert!(get_metacache_block_info(&bad, 0).is_err(), "corrupt block info is an error, not a panic");
}

#[test]
fn block_ranges_answer_whether_a_prefix_lies_before_or_after_them() {
    let metacache_block = MetacacheBlock { first: "d".to_string(), last: "m".to_string(), ..Default::default() };
    assert!(!metacache_block.past_prefix(""), "no prefix: never past");
    assert!(metacache_block.past_prefix("a"), "the block starts after the prefix");
    assert!(!metacache_block.past_prefix("d"), "the block starts with the prefix");
    assert!(!metacache_block.past_prefix("e"));
    assert!(!metacache_block.ended_prefix(""));
    assert!(metacache_block.ended_prefix("a"), "the block's last name sorts after the prefix");
    assert!(!metacache_block.ended_prefix("m"));
}

#[test]
fn block_info_serializes_with_short_keys_and_eos_only_when_set() {
    let metacache_block = MetacacheBlock { n: 3, first: "a".to_string(), last: "b".to_string(), ..Default::default() };
    let kv = metacache_block.header_kv();
    assert_eq!(kv.get("x-s3lite-internal--metacache-part-3").map(String::as_str), Some(r#"{"f":"a","l":"b"}"#));
    let other_metacache_block = MetacacheBlock { n: 0, eos: true, ..Default::default() };
    assert_eq!(other_metacache_block.header_kv().values().next().unwrap(), r#"{"f":"","l":"","eos":true}"#);
}

#[test]
fn an_object_directory_that_is_a_delete_marker_is_hidden_unless_the_listing_is_versioned() {
    let mut list_path_options = opts("b");
    assert!(!skip(&list_path_options, live("d/")), "an object directory that is not a delete marker is an object");
    assert!(skip(&list_path_options, deleted("d/")), "hidden like a directory");
    list_path_options.versioned = true;
    assert!(!skip(&list_path_options, deleted("d/")), "versioned listings show it, and a delete marker below a directory name is not dropped as deleted");
}

#[test]
fn a_directory_is_not_an_object_whose_versions_could_all_be_free_versions() {
    let mut list_path_options = opts("b");
    list_path_options.include_directories = true;
    list_path_options.incl_deleted = true;
    assert!(!skip(&list_path_options, dir("a/")));
}

#[test]
fn a_replication_config_alone_asks_the_env_whether_to_skip() {
    let entry = Arc::new(FakeEnv::default());
    let mut list_path_options = opts("b");
    list_path_options.host = Some(entry.clone());
    list_path_options.replication.config = Some(Default::default());
    assert!(!skip(&list_path_options, live("replicated")));
    assert_eq!(*entry.trigger_calls.lock().unwrap(), vec!["replicated".to_string()]);
}

#[tokio::test]
async fn an_unlimited_gather_keeps_everything() {
    let list_path_options = opts("b");
    let (res, error) = gather(&list_path_options, (0..30).map(|n| live(&format!("e{n:02}"))).collect()).await;
    assert_eq!(res.len(), 30);
    assert!(is_eof(&error.unwrap()));
}

#[tokio::test]
async fn gather_remembers_the_last_skipped_name_only_while_it_has_too_few_results() {
    let mut list_path_options = opts("b");
    list_path_options.limit = 2;
    let (res, _) = gather(&list_path_options, vec![dir("a/"), live("b"), dir("c/")]).await;
    assert_eq!(res.last_skipped_entry, "c/", "fewer results than the limit: the skipped name is the marker to resume at");
    let (res, _) = gather(&list_path_options, vec![live("a"), live("b"), dir("c/")]).await;
    assert_eq!(res.last_skipped_entry, "", "enough results: skipped names no longer matter");
    list_path_options.limit = 0;
    let (res, _) = gather(&list_path_options, vec![live("a"), dir("c/")]).await;
    assert_eq!(res.last_skipped_entry, "", "without a limit nothing is remembered");
}

#[tokio::test]
async fn entries_that_arrive_after_the_listing_was_given_up_are_ignored() {
    env();
    let list_path_options = opts("b");
    let context = Ctx::background().child();
    let (sender, receiver) = tokio::sync::mpsc::channel(8);
    let f = list_path_options.gather_results(&context, receiver);
    context.cancel();
    let (_, error) = f().await;
    assert!(error.is_some());
    sender.send(live("late-1")).await.unwrap();
    sender.send(live("late-2")).await.unwrap();
    drop(sender);
    tokio::time::sleep(std::time::Duration::from_millis(50)).await; // the collector drains and drops what came late
}

#[tokio::test]
async fn nobody_is_told_the_results_of_a_listing_whose_context_ended_before_its_input() {
    env();
    let list_path_options = opts("b");
    let context = Ctx::background().child();
    let (sender, receiver) = tokio::sync::mpsc::channel(8);
    let f = list_path_options.gather_results(&context, receiver);
    sender.send(live("a")).await.unwrap();
    context.cancel();
    drop(sender);
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    let (res, error) = f().await;
    assert!(res.entries.is_empty() && error.is_some(), "the cancellation, not the results");
}

#[test]
fn damaged_and_unusual_block_descriptions_are_searched_through() {
    let part = |n: usize, json: &str| (format!("x-s3lite-internal--metacache-part-{n}"), json.to_string());
    let info = |parts: &[(usize, &str)]| {
        let mut file_info = FileInfo::default();
        file_info.metadata.extend(parts.iter().map(|(n, json)| part(*n, json)));
        file_info
    };
    let mut list_path_options = opts("b");
    list_path_options.marker = "a".to_string();

    // a block description that is not JSON does not settle anything; the next block is looked at
    let (n, error) = list_path_options.find_first_part(&info(&[(0, "not json"), (1, r#"{"f":"a","l":"c"}"#)]));
    assert_eq!((n, error.is_none()), (1, true));
    // the last block of a stream with an empty first name: the last name is looked at
    let (n, error) = list_path_options.find_first_part(&info(&[(0, r#"{"f":"","l":"zz","eos":true}"#)]));
    assert_eq!((n, error.is_none()), (0, true));
    // an empty block that is not the end of the stream settles nothing
    let (n, error) = list_path_options.find_first_part(&info(&[(0, r#"{"f":"","l":""}"#)]));
    assert_eq!(n, -1);
    assert!(format!("{:#}", error.unwrap()).contains("unexpected EOF"));
}

#[test]
fn the_search_for_the_first_block_prints_its_steps_when_the_host_has_debug_output_on() {
    let file_info = block_fi(&[("a", "f", false), ("g", "m", false), ("n", "z", true)]);
    let mut list_path_options = opts("b");
    list_path_options.host = Some(Arc::new(DebugHost));
    list_path_options.marker = "k".to_string();
    assert_eq!(list_path_options.find_first_part(&file_info).0, 1);
    list_path_options.marker = "zz".to_string();
    assert!(is_eof(&list_path_options.find_first_part(&file_info).1.unwrap()));
    list_path_options.marker = "n0".to_string();
    assert_eq!(list_path_options.find_first_part(&block_fi(&[("a", "f", false)])).0, -1);
}

#[tokio::test]
async fn a_collector_that_dies_ends_the_listing_with_an_error_instead_of_leaving_it_waiting() {
    env();
    let mut list_path_options = opts("b");
    list_path_options.lifecycle = Some(Arc::new(Default::default())); // makes the host hook decide about every entry
    let (sender, receiver) = tokio::sync::mpsc::channel(4);
    let f = list_path_options.gather_results(&ctx(), receiver);
    sender.send(live("panic-entry")).await.unwrap(); // the hook of the shared host panics on this name
    drop(sender);
    let (res, error) = f().await;
    assert!(res.entries.is_empty());
    assert!(error.is_some(), "no results and an error: the collector is gone");
}

#[test]
fn formatted_debug_output_is_printed_only_when_the_host_asks_for_it() {
    let quiet = opts("b");
    quiet.debugf("listing %s", &[&"quietly"]);
    let mut loud = opts("b");
    loud.host = Some(Arc::new(DebugHost));
    loud.debugf("listing %s of %d entries", &[&"loudly", &3]);
    loud.debugln(&[&"and a line"]);
}
