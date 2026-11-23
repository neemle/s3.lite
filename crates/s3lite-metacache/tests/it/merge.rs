//! The k-way merge of the per-drive listing streams (`mergeEntryChannels*`): ordering, duplicate collapse, version quorum,
//! directory/object collisions, pending entries with a resolver, terminal errors, cancellation.
use anyhow::anyhow;
use crate::common::{DebugHost, ctx, dir, env, file_info, host, live, names, obj, vid};
use s3lite_metacache::cmd::{MergeHooks, MergeStreams, MetaCacheEntry, merge_entry_channels_with_resolver};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use std::sync::Arc;
use s3lite_metacache::MetacacheHost;
use tokio::sync::mpsc::{channel, Receiver, Sender};

async fn inputs(lists: Vec<Vec<MetaCacheEntry>>) -> Vec<Receiver<MetaCacheEntry>> {
    let mut rxs = Vec::new();
    for entry in lists {
        let (sender, receiver) = channel(64);
        for test_list in entry {
            sender.send(test_list).await.unwrap();
        }
        rxs.push(receiver);
    }
    rxs
}

async fn drain(mut receiver: Receiver<MetaCacheEntry>) -> Vec<MetaCacheEntry> {
    let mut out = Vec::new();
    while let Some(recv) = receiver.recv().await {
        out.push(recv);
    }
    out
}

/// The merge without a resolver and without terminal errors.
async fn merge_entry_channels(host: &dyn MetacacheHost, context: &Ctx, inputs: &mut Vec<Receiver<MetaCacheEntry>>, output: Sender<MetaCacheEntry>, read_quorum: i32) -> anyhow::Result<()> {
    merge_entry_channels_with_resolver(host, context, MergeStreams { inputs, output, read_quorum }, MergeHooks::default()).await
}

async fn run(lists: Vec<Vec<MetaCacheEntry>>, quorum: i32) -> (Vec<MetaCacheEntry>, anyhow::Result<()>) {
    env();
    let mut rxs = inputs(lists).await;
    let (otx, orx) = channel(256);
    let test_merge_entry_channels = merge_entry_channels(env(), &ctx(), &mut rxs, otx, quorum).await;
    (drain(orx).await, test_merge_entry_channels)
}

#[tokio::test]
async fn one_input_passes_through_in_order() {
    let (out, result) = run(vec![vec![live("a"), dir("b/"), live("c")]], 1).await;
    result.unwrap();
    assert_eq!(names(&out), ["a", "b/", "c"]);
}

#[tokio::test]
async fn no_input_ends_at_once() {
    let (out, result) = run(vec![], 1).await;
    result.unwrap();
    assert!(out.is_empty());
}

#[tokio::test]
async fn several_inputs_come_out_sorted_with_every_name_once() {
    let (out, result) = run(vec![vec![live("a"), live("b")], vec![live("b"), live("c")], vec![live("a"), live("c"), live("d")]], 2).await;
    result.unwrap();
    assert_eq!(names(&out), ["a", "b", "c", "d"]);
}

#[tokio::test]
async fn the_same_directory_on_every_drive_is_listed_once() {
    let (out, result) = run(vec![vec![dir("d/")], vec![dir("d/")], vec![dir("d/"), dir("e/")]], 2).await;
    result.unwrap();
    assert_eq!(names(&out), ["d/", "e/"]);
}

#[tokio::test]
async fn versions_of_one_object_are_merged_by_read_quorum() {
    let two = || obj("k", &[(1, 100, false), (2, 200, false)]);
    let one = || obj("k", &[(1, 100, false)]);

    // version 2 is on two of three drives: kept at quorum 2
    let (mut out, result) = run(vec![vec![two()], vec![two()], vec![one()]], 2).await;
    result.unwrap();
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].xlmeta().unwrap().versions.len(), 2);

    // at quorum 3 only the version every drive has survives
    let (mut out, result) = run(vec![vec![two()], vec![two()], vec![one()]], 3).await;
    result.unwrap();
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].xlmeta().unwrap().versions.len(), 1);
    assert_eq!(out[0].file_info("b").unwrap().version_id, vid(1));
}

#[tokio::test]
async fn an_object_wins_over_a_directory_of_the_same_name() {
    // object `a` on drive 0, directory `a/` on drive 1: the directory entry is discarded
    let (out, result) = run(vec![vec![live("a")], vec![dir("a/")]], 1).await;
    result.unwrap();
    assert_eq!(names(&out), ["a"]);
}

#[tokio::test]
async fn a_directory_on_a_lower_drive_index_is_listed_after_the_object_pinned() {
    // pinned (same in the Go source): when the directory comes first the object replaces it as "best", but the directory
    // entry stays on its input and is emitted next, because "a/" sorts after "a". The result depends on the drive order.
    let (out, result) = run(vec![vec![dir("a/")], vec![live("a")]], 1).await;
    result.unwrap();
    assert_eq!(names(&out), ["a", "a/"]);
}

#[tokio::test]
async fn an_unsorted_input_loses_the_entries_that_go_backwards() {
    // inputs must be sorted; the multi-input merge never emits a name at or before the last one it emitted
    let (out, result) = run(vec![vec![live("c"), live("a")], vec![live("b")]], 1).await;
    result.unwrap();
    assert_eq!(names(&out), ["b", "c"]);
}

#[tokio::test]
async fn a_pending_listing_entry_without_a_resolver_is_an_invalid_argument() {
    let pending = MetaCacheEntry { name: "p".to_string(), listing_set: Some(Arc::new(1u8)), ..Default::default() };
    for lists in [vec![vec![pending.clone()]], vec![vec![pending.clone()], vec![live("q")]]] {
        let (_, result) = run(lists, 1).await;
        let error = result.expect_err("a pending entry needs a resolver");
        assert!(format!("{error:#}").to_lowercase().contains("invalid"), "{error:#}");
    }
}

/// A resolver that records the names of every group it is asked about and answers with the entry `p`.
fn recording_resolver(calls: Arc<std::sync::Mutex<Vec<Vec<String>>>>) -> impl FnMut(Vec<MetaCacheEntry>) -> BoxFuture<'static, anyhow::Result<Option<MetaCacheEntry>>> {
    move |group| {
        calls.lock().unwrap().push(group.iter().map(|entry| entry.name.clone()).collect());
        Box::pin(async move { Ok(Some(obj("p", &[(7, 700, false)]))) })
    }
}

/// The terminal-error hook of `inputs` inputs: only the last input reports a failure.
fn failing_last_input(inputs: usize) -> impl Fn(usize) -> anyhow::Result<()> {
    move |index| match index == inputs - 1 {
        true => Err(anyhow::anyhow!("drive {index} failed")),
        false => Ok(()),
    }
}

#[tokio::test]
async fn a_resolver_replaces_the_pending_group_by_its_answer() {
    env();
    for lists in [
        vec![vec![MetaCacheEntry { name: "p".to_string(), listing_set: Some(Arc::new(1u8)), ..Default::default() }]],
        vec![
            vec![MetaCacheEntry { name: "p".to_string(), listing_set: Some(Arc::new(1u8)), ..Default::default() }],
            vec![live("p"), live("z")],
        ],
    ] {
        let mut rxs = inputs(lists).await;
        let (otx, orx) = channel(16);
        let calls = Arc::new(std::sync::Mutex::new(Vec::<Vec<String>>::new()));
        let mut resolver = recording_resolver(calls.clone());
        let channels_with_resolver = merge_entry_channels_with_resolver(env(), &ctx(), MergeStreams { inputs: &mut rxs, output: otx, read_quorum: 1 }, MergeHooks { terminal_err: None, resolve: Some(&mut resolver) }).await;
        channels_with_resolver.unwrap();
        let out = drain(orx).await;
        assert_eq!(out[0].name, "p");
        assert!(out[0].listing_set.is_none(), "the resolved entry is a plain entry");
        assert_eq!(calls.lock().unwrap().len(), 1, "one group was resolved");
        assert!(calls.lock().unwrap()[0].iter().all(|n| n == "p"), "the group holds the entries of one name");
    }
}

#[tokio::test]
async fn a_resolver_that_finds_nothing_drops_the_name() {
    env();
    let mut rxs = inputs(vec![vec![MetaCacheEntry { name: "p".to_string(), listing_set: Some(Arc::new(1u8)), ..Default::default() }, live("q")]]).await;
    let (otx, orx) = channel(16);
    let mut resolver = |_g: Vec<MetaCacheEntry>| -> BoxFuture<'static, anyhow::Result<Option<MetaCacheEntry>>> { Box::pin(async { Ok(None) }) };
    merge_entry_channels_with_resolver(env(), &ctx(), MergeStreams { inputs: &mut rxs, output: otx, read_quorum: 1 }, MergeHooks { terminal_err: None, resolve: Some(&mut resolver) }).await.unwrap();
    assert_eq!(names(&drain(orx).await), ["q"]);
}

#[tokio::test]
async fn a_resolver_error_ends_the_merge() {
    env();
    let mut rxs = inputs(vec![vec![MetaCacheEntry { name: "p".to_string(), listing_set: Some(Arc::new(1u8)), ..Default::default() }]]).await;
    let (otx, _orx) = channel(16);
    let mut resolver = |_g: Vec<MetaCacheEntry>| -> BoxFuture<'static, anyhow::Result<Option<MetaCacheEntry>>> { Box::pin(async { Err(anyhow::anyhow!("quorum lost")) }) };
    let channels_with_resolver = merge_entry_channels_with_resolver(env(), &ctx(), MergeStreams { inputs: &mut rxs, output: otx, read_quorum: 1 }, MergeHooks { terminal_err: None, resolve: Some(&mut resolver) }).await;
    assert!(format!("{:#}", channels_with_resolver.unwrap_err()).contains("quorum lost"));
}

#[tokio::test]
async fn a_resolver_error_ends_the_merge_of_several_inputs_too() {
    env();
    let pending = MetaCacheEntry { name: "p".to_string(), listing_set: Some(Arc::new(1u8)), ..Default::default() };
    let mut rxs = inputs(vec![vec![pending], vec![live("p"), live("z")]]).await;
    let (otx, _orx) = channel(16);
    let mut resolver = |_g: Vec<MetaCacheEntry>| -> BoxFuture<'static, anyhow::Result<Option<MetaCacheEntry>>> { Box::pin(async { Err(anyhow::anyhow!("quorum lost")) }) };
    let merged = merge_entry_channels_with_resolver(env(), &ctx(), MergeStreams { inputs: &mut rxs, output: otx, read_quorum: 1 }, MergeHooks { terminal_err: None, resolve: Some(&mut resolver) }).await;
    assert!(format!("{:#}", merged.unwrap_err()).contains("quorum lost"));
}

#[tokio::test]
async fn a_terminal_error_of_an_input_is_returned_when_that_input_ends() {
    env();
    for n in [1usize, 2] {
        let lists: Vec<Vec<MetaCacheEntry>> = (0..n).map(|_| vec![live("a")]).collect();
        let mut rxs = inputs(lists).await;
        let (otx, _orx) = channel(16);
        let terminal = failing_last_input(n);
        let channels_with_resolver = merge_entry_channels_with_resolver(env(), &ctx(), MergeStreams { inputs: &mut rxs, output: otx, read_quorum: 1 }, MergeHooks { terminal_err: Some(&terminal), resolve: None }).await;
        assert!(format!("{:#}", channels_with_resolver.unwrap_err()).contains(&format!("drive {} failed", n - 1)), "inputs: {n}");
    }
}

#[tokio::test]
async fn a_canceled_context_stops_the_merge_with_its_error() {
    env();
    let context = Ctx::background().child();
    context.cancel();
    let (_tx0, rx0) = channel::<MetaCacheEntry>(4);
    let (_tx1, rx1) = channel::<MetaCacheEntry>(4);
    let (otx, _orx) = channel(4);
    let test_merge_entry_channels = merge_entry_channels(env(), &context, &mut vec![rx0, rx1], otx, 1).await;
    assert!(test_merge_entry_channels.is_err());
    let (_tx2, rx2) = channel::<MetaCacheEntry>(4);
    let (otx2, _orx2) = channel(4);
    assert!(merge_entry_channels(env(), &context, &mut vec![rx2], otx2, 1).await.is_err());
}

#[test]
fn a_panicking_resolver_unwinds_to_the_caller_of_the_merge() {
    env();
    let caught = s3lite_testkit::catch_panic(|| {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let mut rxs = inputs(vec![vec![MetaCacheEntry { name: "p".to_string(), listing_set: Some(Arc::new(1u8)), ..Default::default() }]]).await;
            let (otx, _orx) = channel(4);
            let mut resolver = |_g: Vec<MetaCacheEntry>| -> BoxFuture<'static, anyhow::Result<Option<MetaCacheEntry>>> { panic!("resolver panicked") };
            let _ = merge_entry_channels_with_resolver(env(), &ctx(), MergeStreams { inputs: &mut rxs, output: otx, read_quorum: 1 }, MergeHooks { terminal_err: None, resolve: Some(&mut resolver) }).await;
        })
    });
    assert!(caught.unwrap_err().contains("resolver panicked"));
}

#[tokio::test]
async fn a_closed_output_ends_the_merge_without_an_error() {
    env();
    for lists in [vec![vec![live("a"), live("b")]], vec![vec![live("a")], vec![live("b")]]] {
        let mut rxs = inputs(lists).await;
        let (otx, orx) = channel(1);
        drop(orx);
        merge_entry_channels(env(), &ctx(), &mut rxs, otx, 1).await.expect("the consumer going away is not a failure");
    }
}

fn pending(name: &str) -> MetaCacheEntry {
    MetaCacheEntry { name: name.to_string(), listing_set: Some(Arc::new(1u8)), ..Default::default() }
}

/// An object entry whose xl.meta cannot be decoded.
fn broken(name: &str) -> MetaCacheEntry {
    MetaCacheEntry { name: name.to_string(), metadata: vec![1, 2, 3], ..Default::default() }
}

type Answer = Box<dyn FnMut(Vec<MetaCacheEntry>) -> BoxFuture<'static, anyhow::Result<Option<MetaCacheEntry>>> + Send>;

/// A resolver that answers every group with the same entry.
fn answers(entry: Option<MetaCacheEntry>) -> Answer {
    Box::new(move |_group| {
        let entry = entry.clone();
        Box::pin(async move { Ok(entry) })
    })
}

/// A resolver that answers every group with a new, greater name.
fn counting_answers() -> Answer {
    let mut count = 0;
    Box::new(move |_group| {
        count += 1;
        let entry = live(&format!("r{count:03}"));
        Box::pin(async move { Ok(Some(entry)) })
    })
}

/// The merge of the lists where the input `failing` reports an error when it ends, with an optional resolver.
async fn merge_with(host: &dyn MetacacheHost, lists: Vec<Vec<MetaCacheEntry>>, failing: Option<usize>, mut resolver: Option<Answer>) -> (Vec<MetaCacheEntry>, anyhow::Result<()>) {
    let mut rxs = inputs(lists).await;
    let (otx, orx) = channel(256);
    let terminal = move |index: usize| -> anyhow::Result<()> {
        if Some(index) == failing {
            Err(anyhow::anyhow!("input {index} failed"))
        } else {
            Ok(())
        }
    };
    let hooks = MergeHooks { terminal_err: Some(&terminal), resolve: resolver.as_deref_mut() };
    let result = merge_entry_channels_with_resolver(host, &ctx(), MergeStreams { inputs: &mut rxs, output: otx, read_quorum: 1 }, hooks).await;
    (drain(orx).await, result)
}

#[tokio::test]
async fn the_terminal_error_of_an_input_stops_the_merge_wherever_that_input_ends() {
    env();
    let cases: Vec<(&str, Vec<Vec<MetaCacheEntry>>, usize, bool)> = vec![
        ("while the inputs are filled", vec![vec![], vec![live("a")]], 0, false),
        ("after the best entry was sent", vec![vec![live("a")], vec![live("b")]], 0, false),
        ("while a colliding directory is dropped", vec![vec![live("a")], vec![dir("a/")]], 1, false),
        ("while duplicates are merged", vec![vec![live("k")], vec![live("k")]], 1, false),
        ("while an undecodable best is replaced", vec![vec![broken("k")], vec![live("k")]], 0, false),
        ("while the other inputs of a resolved group advance", vec![vec![pending("p")], vec![live("p")]], 1, true),
        ("while the best input of a resolved group advances", vec![vec![pending("p")], vec![live("p")]], 0, true),
        ("while the directories of a resolved group are dropped", vec![vec![pending("a")], vec![dir("a/")]], 1, true),
        ("behind the only pending entry of a single input", vec![vec![pending("p")]], 0, true),
    ];
    for (when, lists, failing, with_resolver) in cases {
        let resolver = with_resolver.then(|| answers(Some(live("p"))));
        let (_, result) = merge_with(env(), lists, Some(failing), resolver).await;
        let error = result.expect_err(when);
        assert!(format!("{error:#}").contains(&format!("input {failing} failed")), "{when}: {error:#}");
    }
}

#[tokio::test]
async fn an_object_and_an_object_directory_of_the_same_cleaned_name_are_both_listed() {
    let (out, result) = run(vec![vec![live("a")], vec![live("a/")]], 1).await;
    result.unwrap();
    assert_eq!(names(&out), ["a", "a/"], "names that differ by the trailing slash are two entries");
}

#[tokio::test]
async fn the_merge_prints_what_it_drops_when_the_host_has_debug_output_on() {
    let (out, result) = merge_with(&DebugHost, vec![vec![live("a")], vec![dir("a/")]], None, None).await;
    result.unwrap();
    assert_eq!(names(&out), ["a"], "the directory below the object is dropped");
    let (out, result) = merge_with(&DebugHost, vec![vec![dir("a/")], vec![live("a")]], None, None).await;
    result.unwrap();
    assert_eq!(names(&out), ["a", "a/"], "the object replaces the directory as best, the directory follows");
    let (out, result) = merge_with(&DebugHost, vec![vec![live("c"), live("a")], vec![live("b")]], None, None).await;
    result.unwrap();
    assert_eq!(names(&out), ["b", "c"], "an entry that goes backwards is dropped");
}

#[tokio::test]
async fn a_resolved_entry_that_does_not_come_after_the_last_one_is_dropped() {
    env();
    let lists = vec![vec![live("m"), pending("p")], vec![live("z")]];
    let (out, result) = merge_with(env(), lists, None, Some(answers(Some(live("a"))))).await;
    result.unwrap();
    assert_eq!(names(&out), ["m", "z"], "the answer a sorts before the last sent name m");
}

#[tokio::test]
async fn a_pending_entry_that_resolves_to_nothing_at_the_end_of_a_single_input_ends_the_merge() {
    env();
    let (out, result) = merge_with(env(), vec![vec![pending("p")]], None, Some(answers(None))).await;
    result.unwrap();
    assert!(out.is_empty());
}

#[tokio::test]
async fn a_consumer_that_leaves_while_a_group_is_resolved_ends_the_merge_quietly() {
    env();
    let mut rxs = inputs(vec![vec![pending("p")], vec![live("z")]]).await;
    let (otx, orx) = channel(4);
    drop(orx);
    let mut resolver = answers(Some(live("p")));
    let hooks = MergeHooks { terminal_err: None, resolve: Some(resolver.as_mut()) };
    merge_entry_channels_with_resolver(env(), &ctx(), MergeStreams { inputs: &mut rxs, output: otx, read_quorum: 1 }, hooks).await.expect("not a failure");
}

#[tokio::test]
async fn an_undecodable_best_entry_hands_over_to_the_first_decodable_duplicate() {
    env();
    let (mut out, result) = run(vec![vec![broken("k")], vec![obj("k", &[(1, 100, false), (2, 200, false)])]], 1).await;
    result.unwrap();
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].xlmeta().unwrap().versions.len(), 2, "the decodable copy is the one that is listed");
}

#[tokio::test]
async fn an_undecodable_duplicate_is_ignored_and_the_decodable_best_is_kept() {
    let (out, result) = run(vec![vec![live("k")], vec![broken("k")]], 1).await;
    result.unwrap();
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].metadata, live("k").metadata);
}

#[tokio::test]
async fn nothing_decodable_among_the_duplicates_lists_the_first_entry_as_it_is() {
    let (out, result) = run(vec![vec![broken("k")], vec![broken("k")]], 1).await;
    result.unwrap();
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].metadata, vec![1, 2, 3]);
}

#[tokio::test]
async fn the_metadata_buffer_of_a_reusable_best_entry_is_replaced_by_the_merged_one() {
    let reusable = |mut entry: MetaCacheEntry| {
        entry.reusable = true;
        entry
    };
    let two = obj("k", &[(1, 100, false), (2, 200, false)]);
    let (mut out, result) = run(vec![vec![reusable(live("k"))], vec![two]], 1).await;
    result.unwrap();
    assert_eq!(out[0].xlmeta().unwrap().versions.len(), 2, "the merged versions replace the reusable buffer");
}

/// Merges while the consumer reads nothing from a channel of one, and cancels the context after a moment.
async fn merge_until_canceled(lists: Vec<Vec<MetaCacheEntry>>, mut resolver: Option<Answer>) -> anyhow::Result<()> {
    let mut rxs = inputs(lists).await;
    let (otx, _orx) = channel(1);
    let context = ctx().child();
    let canceler = context.clone();
    let hooks = MergeHooks { terminal_err: None, resolve: resolver.as_deref_mut() };
    let merge = merge_entry_channels_with_resolver(env(), &context, MergeStreams { inputs: &mut rxs, output: otx, read_quorum: 1 }, hooks);
    let cancel = async move {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        canceler.cancel();
    };
    tokio::join!(merge, cancel).0
}

#[tokio::test]
async fn a_merge_that_waits_for_a_slow_consumer_is_canceled_with_the_context() {
    env();
    let several = || (0..4).map(|n| live(&format!("e{n}"))).collect::<Vec<_>>();
    let cases: Vec<(&str, Vec<Vec<MetaCacheEntry>>, Option<Answer>)> = vec![
        ("a single input", vec![several()], None),
        ("several inputs", vec![several(), vec![live("f0")]], None),
        ("resolved groups", vec![vec![pending("p0"), pending("p1"), pending("p2")], vec![live("z")]], Some(counting_answers())),
    ];
    for (what, lists, resolver) in cases {
        let error = merge_until_canceled(lists, resolver).await.expect_err(what);
        assert!(error.to_string().to_lowercase().contains("cancel"), "{what}: {error:#}");
    }
}

#[tokio::test]
async fn a_single_pending_entry_waiting_for_the_next_one_is_canceled_with_the_context() {
    env();
    let (sender, receiver) = channel(4);
    sender.send(pending("p")).await.unwrap();
    let mut rxs = vec![receiver];
    let (otx, _orx) = channel(4);
    let context = ctx().child();
    let canceler = context.clone();
    let mut resolver = answers(Some(live("p")));
    let hooks = MergeHooks { terminal_err: None, resolve: Some(resolver.as_mut()) };
    let merge = merge_entry_channels_with_resolver(env(), &context, MergeStreams { inputs: &mut rxs, output: otx, read_quorum: 1 }, hooks);
    let cancel = async move {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        canceler.cancel();
    };
    let (result, ()) = tokio::join!(merge, cancel);
    assert!(result.is_err());
    drop(sender);
}

#[tokio::test]
async fn a_group_that_resolves_to_nothing_is_dropped_from_a_merge_of_several_inputs() {
    env();
    let (out, result) = merge_with(env(), vec![vec![pending("p")], vec![live("z")]], None, Some(answers(None))).await;
    result.unwrap();
    assert_eq!(names(&out), ["z"]);
}

#[tokio::test]
async fn a_best_entry_whose_merged_xl_meta_cannot_be_encoded_is_listed_as_it_was() {
    let mut damaged = s3lite_types::cmd::XlMetaV2::default();
    damaged.add_version(file_info("k", (1, 100, false))).unwrap();
    damaged.data = s3lite_types::cmd::XlMetaInlineData(vec![0x7f]); // an unknown version of the inline data
    let best = MetaCacheEntry { name: "k".to_string(), metadata: live("k").metadata, cached: Some(Box::new(damaged)), ..Default::default() };
    let (out, result) = run(vec![vec![best], vec![obj("k", &[(1, 100, false), (2, 200, false)])]], 1).await;
    result.unwrap();
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].metadata, live("k").metadata, "the merge was dropped, the entry kept its own metadata");
}
