//! `listPathOptions`: which entries a listing keeps (prefix, delimiter, marker, deleted, recursion), the cache key paths,
//! `gatherResults` limits and the block index lookups.
use super::common::*;
use s3lite_ctx::Ctx;
use s3lite_gostd::prelude::GoTime as _;
use s3lite_metacache::cmd::*;
use s3lite_types::cmd::FileInfo;
use std::sync::Arc;

fn skip(o: &listPathOptions, mut e: metaCacheEntry) -> bool {
    env();
    o.shouldSkip(&ctx(), &mut e)
}

#[test]
fn base_dir_is_the_directory_part_of_a_prefix_with_a_trailing_slash() {
    let table = [("", ""), ("obj", ""), ("/", ""), ("a/", "a/"), ("a/b/obj", "a/b/"), ("a/b/", "a/b/"), ("a/b", "a/")];
    for (prefix, want) in table {
        assert_eq!(baseDirFromPrefix(prefix), want, "prefix {:?}", prefix);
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
        o.Prefix = prefix.to_string();
        o.BaseDir = base.to_string();
        o.SetFilter();
        assert_eq!(o.FilterPrefix, want, "prefix {:?} base {:?}", prefix, base);
    }
}

#[test]
fn cache_blocks_live_below_the_bucket_cache_prefix_of_their_id() {
    assert_eq!(metacachePrefix, ".metacache");
    assert_eq!(metacachePrefixForID("bkt", "id1"), "buckets/bkt/.metacache/id1");
    let mut o = opts("bkt");
    o.ID = "id1".to_string();
    assert_eq!(o.objectPath(0), "buckets/bkt/.metacache/id1/block-0.s2");
    assert_eq!(o.objectPath(12), "buckets/bkt/.metacache/id1/block-12.s2");
}

#[test]
fn a_new_cache_copies_the_listing_identity_and_starts_scanning() {
    let mut o = opts("bkt");
    o.ID = "id9".to_string();
    o.BaseDir = "a/".to_string();
    o.FilterPrefix = "f".to_string();
    o.Recursive = false;
    let m = o.newMetacache();
    assert_eq!((m.id.as_str(), m.bucket.as_str(), m.root.as_str(), m.filter.as_str()), ("id9", "bkt", "a/", "f"));
    assert!(!m.recursive);
    assert_eq!(m.status, scanStateStarted);
    assert_eq!(m.dataVersion, metacacheStreamVersion);
    assert!(m.ended.is_zero(), "a running cache has not ended");
    assert!(!m.started.is_zero() && !m.lastHandout.is_zero() && !m.lastUpdate.is_zero());
    assert_eq!(m.error, "");
}

#[test]
fn directories_are_dropped_unless_requested() {
    let mut o = opts("b");
    assert!(skip(&o, dir("a/")), "directories are skipped by default");
    o.IncludeDirectories = true;
    assert!(!skip(&o, dir("a/")));
    assert!(!skip(&o, live("a")));
}

#[test]
fn entries_before_the_marker_or_outside_the_prefix_are_dropped() {
    let mut o = opts("b");
    o.Marker = "m".to_string();
    assert!(skip(&o, live("a")), "before the marker");
    assert!(!skip(&o, live("m")), "the marker itself is kept: the response starts at the first entry >= marker");
    assert!(!skip(&o, live("z")));
    let mut p = opts("b");
    p.Prefix = "photos/".to_string();
    assert!(skip(&p, live("docs/a")));
    assert!(!skip(&p, live("photos/a")));
}

#[test]
fn a_delimiter_collapses_directories_that_have_no_separator_below_the_prefix() {
    let mut o = opts("b");
    o.IncludeDirectories = true;
    o.Separator = "/".to_string();
    o.Prefix = "a/".to_string();
    assert!(skip(&o, dir("a/")), "the prefix directory itself has nothing below it");
    assert!(!skip(&o, dir("a/b/")), "a child directory is a common prefix");
}

#[test]
fn a_non_recursive_listing_keeps_only_direct_children() {
    let mut o = opts("b");
    o.Recursive = false;
    o.Separator = "/".to_string();
    o.Prefix = "a/".to_string();
    o.IncludeDirectories = true;
    assert!(!skip(&o, live("a/x")));
    assert!(skip(&o, live("a/b/x")), "two levels down");
    assert!(!skip(&o, dir("a/b/")), "the directory of the next level is the common prefix");
    let mut root = opts("b");
    root.Recursive = false;
    root.Separator = "/".to_string();
    assert!(!skip(&root, live("top")));
    assert!(skip(&root, live("d/top")));
}

#[test]
fn delete_markers_are_hidden_unless_deleted_entries_are_included() {
    let mut o = opts("b");
    assert!(skip(&o, deleted("gone")), "latest version is a delete marker");
    assert!(!skip(&o, live("here")));
    o.InclDeleted = true;
    assert!(!skip(&o, deleted("gone")));
}

#[test]
fn an_unreadable_xl_meta_is_never_listed() {
    // v2 metadata that cannot be loaded answers true to isLatestDeletemarker (hidden from plain listings) and to
    // isAllFreeVersions (hidden when deleted entries are included): it is skipped either way.
    let mut bad = xl_bytes("bad", &[(1, 100, false)]);
    let n = bad.len();
    bad.truncate(n / 2);
    let broken = metaCacheEntry { name: "bad".to_string(), metadata: bad, ..Default::default() };
    let mut o = opts("b");
    assert!(skip(&o, broken.clone()));
    o.InclDeleted = true;
    assert!(skip(&o, broken), "skipped as an all-free-versions entry instead");
}

#[test]
fn a_lifecycle_or_replication_config_asks_the_env_whether_to_skip() {
    let e = env();
    e.skip_names.lock().unwrap().insert("expired".to_string());
    e.trigger_calls.lock().unwrap().clear();

    let plain = opts("b");
    assert!(!skip(&plain, live("expired")), "no lifecycle: the hook is not consulted");
    assert!(e.trigger_calls.lock().unwrap().is_empty());

    let mut o = opts("b");
    o.Lifecycle = Some(Arc::new(Default::default()));
    assert!(skip(&o, live("expired")), "the hook said: expired");
    assert!(!skip(&o, live("fresh")));
    assert_eq!(*e.trigger_calls.lock().unwrap(), vec!["expired".to_string(), "fresh".to_string()]);
    e.skip_names.lock().unwrap().clear();
}

#[test]
fn a_panicking_env_hook_unwinds_to_the_caller_and_leaves_the_options_usable() {
    let mut o = opts("b");
    o.Lifecycle = Some(Arc::new(Default::default()));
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
    o.Lifecycle = Some(Arc::new(Default::default()));
    o.setBucketMeta(&ctx()).await;
    assert!(e.meta_calls.load(std::sync::atomic::Ordering::SeqCst) > before);
    assert!(o.Lifecycle.is_none(), "the env had no lifecycle: the stale one is replaced");
    assert!(o.Versioning.is_none());
    assert!(o.Replication.Config.is_none());
}

async fn gather(o: &listPathOptions, entries: Vec<metaCacheEntry>) -> (metaCacheEntriesSorted, Option<anyhow::Error>) {
    env();
    let (tx, rx) = tokio::sync::mpsc::channel(64);
    let f = o.gatherResults(&ctx(), rx);
    for e in entries {
        tx.send(e).await.unwrap();
    }
    drop(tx);
    f().await
}

#[tokio::test]
async fn gather_returns_every_kept_entry_and_eof_when_the_input_ends_before_the_limit() {
    let mut o = opts("b");
    o.Limit = 10;
    let (res, err) = gather(&o, vec![live("a"), deleted("b"), live("c")]).await;
    assert_eq!(names(&res.o), ["a", "c"], "the delete marker is filtered");
    assert!(is_eof(&err.expect("EOF marks that the listing is complete")));
}

#[tokio::test]
async fn gather_stops_at_the_limit_without_eof_when_more_entries_follow() {
    let mut o = opts("b");
    o.Limit = 2;
    let (res, err) = gather(&o, vec![live("a"), live("b"), live("c"), live("d")]).await;
    assert_eq!(names(&res.o), ["a", "b"]);
    assert!(err.is_none(), "more results exist: not EOF");
}

#[tokio::test]
async fn gather_with_exactly_the_limit_still_reports_eof() {
    let mut o = opts("b");
    o.Limit = 2;
    let (res, err) = gather(&o, vec![live("a"), live("b")]).await;
    assert_eq!(names(&res.o), ["a", "b"]);
    assert!(is_eof(&err.unwrap()), "nothing follows the limit");
}

#[tokio::test]
async fn gather_with_a_canceled_context_returns_the_cancellation() {
    env();
    let o = opts("b");
    let cx = Ctx::background().child();
    let (tx, rx) = tokio::sync::mpsc::channel(4);
    let f = o.gatherResults(&cx, rx);
    cx.cancel();
    let (res, err) = f().await;
    assert!(res.o.is_empty());
    assert!(err.is_some(), "a canceled listing reports the context error");
    drop(tx);
}

fn block_fi(blocks: &[(&str, &str, bool)]) -> FileInfo {
    let mut fi = FileInfo::default();
    for (i, (first, last, eos)) in blocks.iter().enumerate() {
        let b = metacacheBlock { n: i as i32, First: first.to_string(), Last: last.to_string(), EOS: *eos, ..Default::default() };
        fi.Metadata.extend(b.headerKV().unwrap());
    }
    fi
}

#[test]
fn the_first_part_is_the_block_whose_range_reaches_the_marker() {
    let fi = block_fi(&[("a", "f", false), ("g", "m", false), ("n", "z", true)]);
    let mut o = opts("b");
    assert_eq!(o.findFirstPart(&fi).0, 0, "no marker or prefix: start at block 0");
    o.Marker = "h".to_string();
    let (n, err) = o.findFirstPart(&fi);
    assert_eq!((n, err.is_none()), (1, true), "block 1 spans g..m");
    o.Marker = "g".to_string();
    assert_eq!(o.findFirstPart(&fi).0, 1);
    o.Marker = "".to_string();
    o.Prefix = "n".to_string();
    assert_eq!(o.findFirstPart(&fi).0, 2, "without a marker the prefix is searched");
}

#[test]
fn a_marker_beyond_the_last_block_is_eof_and_a_missing_block_is_unexpected_eof() {
    let fi = block_fi(&[("a", "f", false), ("g", "m", true)]);
    let mut o = opts("b");
    o.Marker = "zz".to_string();
    let (_, err) = o.findFirstPart(&fi);
    assert!(is_eof(&err.unwrap()), "past the end of the stream");

    // the block that would hold the marker has not been written yet
    let partial = block_fi(&[("a", "f", false)]);
    let (n, err) = o.findFirstPart(&partial);
    assert_eq!(n, -1);
    assert!(format!("{:#}", err.unwrap()).contains("unexpected EOF"));
}

#[test]
fn an_empty_end_of_stream_block_means_the_listing_found_nothing() {
    let fi = block_fi(&[("", "", true)]);
    let mut o = opts("b");
    o.Marker = "a".to_string();
    let (n, err) = o.findFirstPart(&fi);
    assert_eq!(n, 0);
    assert!(err.is_some(), "file not found");
}

#[test]
fn block_info_is_read_back_from_the_metadata_key_of_its_number() {
    let fi = block_fi(&[("a", "f", false), ("g", "m", true)]);
    let b = getMetacacheBlockInfo(&fi, 1).unwrap();
    assert_eq!((b.First.as_str(), b.Last.as_str(), b.EOS), ("g", "m", true));
    let missing = getMetacacheBlockInfo(&fi, 2);
    assert!(format!("{:#}", missing.err().unwrap()).contains("unexpected EOF"));
    let mut bad = FileInfo::default();
    bad.Metadata.insert("x-minio-internal--metacache-part-0".to_string(), "not json".to_string());
    assert!(getMetacacheBlockInfo(&bad, 0).is_err(), "corrupt block info is an error, not a panic");
}

#[test]
fn block_ranges_answer_whether_a_prefix_lies_before_or_after_them() {
    let b = metacacheBlock { First: "d".to_string(), Last: "m".to_string(), ..Default::default() };
    assert!(!b.pastPrefix(""), "no prefix: never past");
    assert!(b.pastPrefix("a"), "the block starts after the prefix");
    assert!(!b.pastPrefix("d"), "the block starts with the prefix");
    assert!(!b.pastPrefix("e"));
    assert!(!b.endedPrefix(""));
    assert!(b.endedPrefix("a"), "the block's last name sorts after the prefix");
    assert!(!b.endedPrefix("m"));
}

#[test]
fn block_info_serializes_with_short_keys_and_eos_only_when_set() {
    let b = metacacheBlock { n: 3, First: "a".to_string(), Last: "b".to_string(), ..Default::default() };
    let kv = b.headerKV().unwrap();
    assert_eq!(kv.get("x-minio-internal--metacache-part-3").map(String::as_str), Some(r#"{"f":"a","l":"b"}"#));
    let e = metacacheBlock { n: 0, EOS: true, ..Default::default() };
    assert_eq!(e.headerKV().unwrap().values().next().unwrap(), r#"{"f":"","l":"","eos":true}"#);
}
