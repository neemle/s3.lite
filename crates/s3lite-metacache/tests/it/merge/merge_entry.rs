use crate::common::*;
use s3lite_metacache::cmd::*;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use std::sync::Arc;
use s3lite_metacache::MetacacheHost;
use tokio::sync::mpsc::{Receiver, Sender, channel};
use crate::merge::merge_resolver::{broken, drain, inputs, pending, run};
use crate::merge::answer::Answer;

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
