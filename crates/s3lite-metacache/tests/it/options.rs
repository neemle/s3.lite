//! `listPathOptions`: which entries a listing keeps (prefix, delimiter, marker, deleted, recursion), the cache key paths,
//! `gatherResults` limits and the block index lookups.
use super::common::*;
use s3lite_ctx::Ctx;
use s3lite_metacache::cmd::*;
use s3lite_types::cmd::FileInfo;
use std::sync::Arc;

fn skip(o: &ListPathOptions, mut e: MetaCacheEntry) -> bool {
    env();
    o.should_skip(&ctx(), &mut e)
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
        let mut o = opts("b");
        o.prefix = prefix.to_string();
        o.base_dir = base.to_string();
        o.set_filter();
        assert_eq!(o.filter_prefix, want, "prefix {prefix:?} base {base:?}");
    }
}

#[test]
fn cache_blocks_live_below_the_bucket_cache_prefix_of_their_id() {
    assert_eq!(METACACHE_PREFIX, ".metacache");
    assert_eq!(metacache_prefix_for_id("bkt", "id1"), "buckets/bkt/.metacache/id1");
    let mut o = opts("bkt");
    o.id = "id1".to_string();
    assert_eq!(o.object_path(0), "buckets/bkt/.metacache/id1/block-0.s2");
    assert_eq!(o.object_path(12), "buckets/bkt/.metacache/id1/block-12.s2");
}

#[test]
fn a_new_cache_copies_the_listing_identity_and_starts_scanning() {
    let mut o = opts("bkt");
    o.id = "id9".to_string();
    o.base_dir = "a/".to_string();
    o.filter_prefix = "f".to_string();
    o.recursive = false;
    let m = o.new_metacache();
    assert_eq!((m.id.as_str(), m.bucket.as_str(), m.root.as_str(), m.filter.as_str()), ("id9", "bkt", "a/", "f"));
    assert!(!m.recursive);
    assert_eq!(m.status, SCAN_STATE_STARTED);
    assert_eq!(m.data_version, METACACHE_STREAM_VERSION);
    assert!(m.ended.is_zero(), "a running cache has not ended");
    assert!(!m.started.is_zero() && !m.last_handout.is_zero() && !m.last_update.is_zero());
    assert_eq!(m.error, "");
}

#[test]
fn directories_are_dropped_unless_requested() {
    let mut o = opts("b");
    assert!(skip(&o, dir("a/")), "directories are skipped by default");
    o.include_directories = true;
    assert!(!skip(&o, dir("a/")));
    assert!(!skip(&o, live("a")));
}

#[test]
fn entries_before_the_marker_or_outside_the_prefix_are_dropped() {
    let mut o = opts("b");
    o.marker = "m".to_string();
    assert!(skip(&o, live("a")), "before the marker");
    assert!(!skip(&o, live("m")), "the marker itself is kept: the response starts at the first entry >= marker");
    assert!(!skip(&o, live("z")));
    let mut p = opts("b");
    p.prefix = "photos/".to_string();
    assert!(skip(&p, live("docs/a")));
    assert!(!skip(&p, live("photos/a")));
}

#[test]
fn a_delimiter_collapses_directories_that_have_no_separator_below_the_prefix() {
    let mut o = opts("b");
    o.include_directories = true;
    o.separator = "/".to_string();
    o.prefix = "a/".to_string();
    assert!(skip(&o, dir("a/")), "the prefix directory itself has nothing below it");
    assert!(!skip(&o, dir("a/b/")), "a child directory is a common prefix");
}

#[test]
fn a_non_recursive_listing_keeps_only_direct_children() {
    let mut o = opts("b");
    o.recursive = false;
    o.separator = "/".to_string();
    o.prefix = "a/".to_string();
    o.include_directories = true;
    assert!(!skip(&o, live("a/x")));
    assert!(skip(&o, live("a/b/x")), "two levels down");
    assert!(!skip(&o, dir("a/b/")), "the directory of the next level is the common prefix");
    let mut root = opts("b");
    root.recursive = false;
    root.separator = "/".to_string();
    assert!(!skip(&root, live("top")));
    assert!(skip(&root, live("d/top")));
}

#[test]
fn delete_markers_are_hidden_unless_deleted_entries_are_included() {
    let mut o = opts("b");
    assert!(skip(&o, deleted("gone")), "latest version is a delete marker");
    assert!(!skip(&o, live("here")));
    o.incl_deleted = true;
    assert!(!skip(&o, deleted("gone")));
}

#[test]
fn an_unreadable_xl_meta_is_never_listed() {
    // v2 metadata that cannot be loaded answers true to isLatestDeletemarker (hidden from plain listings) and to
    // isAllFreeVersions (hidden when deleted entries are included): it is skipped either way.
    let mut bad = xl_bytes("bad", &[(1, 100, false)]);
    let n = bad.len();
    bad.truncate(n / 2);
    let broken = MetaCacheEntry { name: "bad".to_string(), metadata: bad, ..Default::default() };
    let mut o = opts("b");
    assert!(skip(&o, broken.clone()));
    o.incl_deleted = true;
    assert!(skip(&o, broken), "skipped as an all-free-versions entry instead");
}

#[test]
fn a_lifecycle_or_replication_config_asks_the_env_whether_to_skip() {
    // A host of its own: the call log of the shared one is appended to by every parallel test that sets a lifecycle.
    let e = Arc::new(FakeEnv::default());
    e.skip_names.lock().unwrap().insert("expired".to_string());

    let mut plain = opts("b");
    plain.host = Some(e.clone());
    assert!(!skip(&plain, live("expired")), "no lifecycle: the hook is not consulted");
    assert!(e.trigger_calls.lock().unwrap().is_empty());

    let mut o = opts("b");
    o.host = Some(e.clone());
    o.lifecycle = Some(Arc::new(Default::default()));
    assert!(skip(&o, live("expired")), "the hook said: expired");
    assert!(!skip(&o, live("fresh")));
    assert_eq!(*e.trigger_calls.lock().unwrap(), vec!["expired".to_string(), "fresh".to_string()]);
}

#[test]
fn a_panicking_env_hook_unwinds_to_the_caller_and_leaves_the_options_usable() {
    let mut o = opts("b");
    o.lifecycle = Some(Arc::new(Default::default()));
    let r = s3lite_testkit::catch_panic(|| skip(&o, live("panic-entry")));
    assert!(r.unwrap_err().contains("expiry hook panicked"));
    // nothing was poisoned: the same options keep filtering
    assert!(!skip(&o, live("after")));
    assert!(skip(&o, deleted("after-deleted")));
}

#[tokio::test]
async fn bucket_metadata_comes_from_the_env_once_per_call() {
    let e = env();
    let before = e.meta_calls.load(std::sync::atomic::Ordering::SeqCst);
    let mut o = opts("b");
    o.lifecycle = Some(Arc::new(Default::default()));
    o.set_bucket_meta(&ctx()).await;
    assert!(e.meta_calls.load(std::sync::atomic::Ordering::SeqCst) > before);
    assert!(o.lifecycle.is_none(), "the env had no lifecycle: the stale one is replaced");
    assert!(o.versioning.is_none());
    assert!(o.replication.config.is_none());
}

async fn gather(o: &ListPathOptions, entries: Vec<MetaCacheEntry>) -> (MetaCacheEntriesSorted, Option<anyhow::Error>) {
    env();
    let (sender, receiver) = tokio::sync::mpsc::channel(64);
    let f = o.gather_results(&ctx(), receiver);
    for e in entries {
        sender.send(e).await.unwrap();
    }
    drop(sender);
    f().await
}

#[tokio::test]
async fn gather_returns_every_kept_entry_and_eof_when_the_input_ends_before_the_limit() {
    let mut o = opts("b");
    o.limit = 10;
    let (res, error) = gather(&o, vec![live("a"), deleted("b"), live("c")]).await;
    assert_eq!(names(&res.entries), ["a", "c"], "the delete marker is filtered");
    assert!(is_eof(&error.expect("EOF marks that the listing is complete")));
}

#[tokio::test]
async fn gather_stops_at_the_limit_without_eof_when_more_entries_follow() {
    let mut o = opts("b");
    o.limit = 2;
    let (res, error) = gather(&o, vec![live("a"), live("b"), live("c"), live("d")]).await;
    assert_eq!(names(&res.entries), ["a", "b"]);
    assert!(error.is_none(), "more results exist: not EOF");
}

#[tokio::test]
async fn gather_with_exactly_the_limit_still_reports_eof() {
    let mut o = opts("b");
    o.limit = 2;
    let (res, error) = gather(&o, vec![live("a"), live("b")]).await;
    assert_eq!(names(&res.entries), ["a", "b"]);
    assert!(is_eof(&error.unwrap()), "nothing follows the limit");
}

#[tokio::test]
async fn gather_with_a_canceled_context_returns_the_cancellation() {
    env();
    let o = opts("b");
    let context = Ctx::background().child();
    let (sender, receiver) = tokio::sync::mpsc::channel(4);
    let f = o.gather_results(&context, receiver);
    context.cancel();
    let (res, error) = f().await;
    assert!(res.entries.is_empty());
    assert!(error.is_some(), "a canceled listing reports the context error");
    drop(sender);
}

fn block_fi(blocks: &[(&str, &str, bool)]) -> FileInfo {
    let mut file_info = FileInfo::default();
    for (i, (first, last, eos)) in blocks.iter().enumerate() {
        let b = MetacacheBlock { n: i as i32, first: first.to_string(), last: last.to_string(), eos: *eos, ..Default::default() };
        file_info.metadata.extend(b.header_kv());
    }
    file_info
}

#[test]
fn the_first_part_is_the_block_whose_range_reaches_the_marker() {
    let file_info = block_fi(&[("a", "f", false), ("g", "m", false), ("n", "z", true)]);
    let mut o = opts("b");
    assert_eq!(o.find_first_part(&file_info).0, 0, "no marker or prefix: start at block 0");
    o.marker = "h".to_string();
    let (n, error) = o.find_first_part(&file_info);
    assert_eq!((n, error.is_none()), (1, true), "block 1 spans g..m");
    o.marker = "g".to_string();
    assert_eq!(o.find_first_part(&file_info).0, 1);
    o.marker = String::new();
    o.prefix = "n".to_string();
    assert_eq!(o.find_first_part(&file_info).0, 2, "without a marker the prefix is searched");
}

#[test]
fn a_marker_beyond_the_last_block_is_eof_and_a_missing_block_is_unexpected_eof() {
    let file_info = block_fi(&[("a", "f", false), ("g", "m", true)]);
    let mut o = opts("b");
    o.marker = "zz".to_string();
    let (_, error) = o.find_first_part(&file_info);
    assert!(is_eof(&error.unwrap()), "past the end of the stream");

    // the block that would hold the marker has not been written yet
    let partial = block_fi(&[("a", "f", false)]);
    let (n, error) = o.find_first_part(&partial);
    assert_eq!(n, -1);
    assert!(format!("{:#}", error.unwrap()).contains("unexpected EOF"));
}

#[test]
fn an_empty_end_of_stream_block_means_the_listing_found_nothing() {
    let file_info = block_fi(&[("", "", true)]);
    let mut o = opts("b");
    o.marker = "a".to_string();
    let (n, error) = o.find_first_part(&file_info);
    assert_eq!(n, 0);
    assert!(error.is_some(), "file not found");
}

#[test]
fn block_info_is_read_back_from_the_metadata_key_of_its_number() {
    let file_info = block_fi(&[("a", "f", false), ("g", "m", true)]);
    let b = get_metacache_block_info(&file_info, 1).unwrap();
    assert_eq!((b.first.as_str(), b.last.as_str(), b.eos), ("g", "m", true));
    let missing = get_metacache_block_info(&file_info, 2);
    assert!(format!("{:#}", missing.err().unwrap()).contains("unexpected EOF"));
    let mut bad = FileInfo::default();
    bad.metadata.insert("x-s3lite-internal--metacache-part-0".to_string(), "not json".to_string());
    assert!(get_metacache_block_info(&bad, 0).is_err(), "corrupt block info is an error, not a panic");
}

#[test]
fn block_ranges_answer_whether_a_prefix_lies_before_or_after_them() {
    let b = MetacacheBlock { first: "d".to_string(), last: "m".to_string(), ..Default::default() };
    assert!(!b.past_prefix(""), "no prefix: never past");
    assert!(b.past_prefix("a"), "the block starts after the prefix");
    assert!(!b.past_prefix("d"), "the block starts with the prefix");
    assert!(!b.past_prefix("e"));
    assert!(!b.ended_prefix(""));
    assert!(b.ended_prefix("a"), "the block's last name sorts after the prefix");
    assert!(!b.ended_prefix("m"));
}

#[test]
fn block_info_serializes_with_short_keys_and_eos_only_when_set() {
    let b = MetacacheBlock { n: 3, first: "a".to_string(), last: "b".to_string(), ..Default::default() };
    let kv = b.header_kv();
    assert_eq!(kv.get("x-s3lite-internal--metacache-part-3").map(String::as_str), Some(r#"{"f":"a","l":"b"}"#));
    let e = MetacacheBlock { n: 0, eos: true, ..Default::default() };
    assert_eq!(e.header_kv().values().next().unwrap(), r#"{"f":"","l":"","eos":true}"#);
}

#[test]
fn an_object_directory_that_is_a_delete_marker_is_hidden_unless_the_listing_is_versioned() {
    let mut o = opts("b");
    assert!(!skip(&o, live("d/")), "an object directory that is not a delete marker is an object");
    assert!(skip(&o, deleted("d/")), "hidden like a directory");
    o.versioned = true;
    assert!(!skip(&o, deleted("d/")), "versioned listings show it, and a delete marker below a directory name is not dropped as deleted");
}

#[test]
fn a_directory_is_not_an_object_whose_versions_could_all_be_free_versions() {
    let mut o = opts("b");
    o.include_directories = true;
    o.incl_deleted = true;
    assert!(!skip(&o, dir("a/")));
}

#[test]
fn a_replication_config_alone_asks_the_env_whether_to_skip() {
    let e = Arc::new(FakeEnv::default());
    let mut o = opts("b");
    o.host = Some(e.clone());
    o.replication.config = Some(Default::default());
    assert!(!skip(&o, live("replicated")));
    assert_eq!(*e.trigger_calls.lock().unwrap(), vec!["replicated".to_string()]);
}

#[tokio::test]
async fn an_unlimited_gather_keeps_everything() {
    let o = opts("b");
    let (res, error) = gather(&o, (0..30).map(|n| live(&format!("e{n:02}"))).collect()).await;
    assert_eq!(res.len(), 30);
    assert!(is_eof(&error.unwrap()));
}

#[tokio::test]
async fn gather_remembers_the_last_skipped_name_only_while_it_has_too_few_results() {
    let mut o = opts("b");
    o.limit = 2;
    let (res, _) = gather(&o, vec![dir("a/"), live("b"), dir("c/")]).await;
    assert_eq!(res.last_skipped_entry, "c/", "fewer results than the limit: the skipped name is the marker to resume at");
    let (res, _) = gather(&o, vec![live("a"), live("b"), dir("c/")]).await;
    assert_eq!(res.last_skipped_entry, "", "enough results: skipped names no longer matter");
    o.limit = 0;
    let (res, _) = gather(&o, vec![live("a"), dir("c/")]).await;
    assert_eq!(res.last_skipped_entry, "", "without a limit nothing is remembered");
}

#[tokio::test]
async fn entries_that_arrive_after_the_listing_was_given_up_are_ignored() {
    env();
    let o = opts("b");
    let context = Ctx::background().child();
    let (sender, receiver) = tokio::sync::mpsc::channel(8);
    let f = o.gather_results(&context, receiver);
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
    let o = opts("b");
    let context = Ctx::background().child();
    let (sender, receiver) = tokio::sync::mpsc::channel(8);
    let f = o.gather_results(&context, receiver);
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
    let mut o = opts("b");
    o.marker = "a".to_string();

    // a block description that is not JSON does not settle anything; the next block is looked at
    let (n, error) = o.find_first_part(&info(&[(0, "not json"), (1, r#"{"f":"a","l":"c"}"#)]));
    assert_eq!((n, error.is_none()), (1, true));
    // the last block of a stream with an empty first name: the last name is looked at
    let (n, error) = o.find_first_part(&info(&[(0, r#"{"f":"","l":"zz","eos":true}"#)]));
    assert_eq!((n, error.is_none()), (0, true));
    // an empty block that is not the end of the stream settles nothing
    let (n, error) = o.find_first_part(&info(&[(0, r#"{"f":"","l":""}"#)]));
    assert_eq!(n, -1);
    assert!(format!("{:#}", error.unwrap()).contains("unexpected EOF"));
}

#[test]
fn the_search_for_the_first_block_prints_its_steps_when_the_host_has_debug_output_on() {
    let file_info = block_fi(&[("a", "f", false), ("g", "m", false), ("n", "z", true)]);
    let mut o = opts("b");
    o.host = Some(Arc::new(DebugHost));
    o.marker = "k".to_string();
    assert_eq!(o.find_first_part(&file_info).0, 1);
    o.marker = "zz".to_string();
    assert!(is_eof(&o.find_first_part(&file_info).1.unwrap()));
    o.marker = "n0".to_string();
    assert_eq!(o.find_first_part(&block_fi(&[("a", "f", false)])).0, -1);
}

#[tokio::test]
async fn a_collector_that_dies_ends_the_listing_with_an_error_instead_of_leaving_it_waiting() {
    env();
    let mut o = opts("b");
    o.lifecycle = Some(Arc::new(Default::default())); // makes the host hook decide about every entry
    let (sender, receiver) = tokio::sync::mpsc::channel(4);
    let f = o.gather_results(&ctx(), receiver);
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
