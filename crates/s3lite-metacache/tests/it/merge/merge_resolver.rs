use crate::common::*;
use s3lite_metacache::cmd::*;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use std::sync::Arc;
use s3lite_metacache::MetacacheHost;
use tokio::sync::mpsc::{Receiver, Sender, channel};

pub(super) async fn inputs(lists: Vec<Vec<MetaCacheEntry>>) -> Vec<Receiver<MetaCacheEntry>> {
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

pub(super) async fn drain(mut receiver: Receiver<MetaCacheEntry>) -> Vec<MetaCacheEntry> {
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

pub(super) async fn run(lists: Vec<Vec<MetaCacheEntry>>, quorum: i32) -> (Vec<MetaCacheEntry>, anyhow::Result<()>) {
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
    // pinned (same in the reference source): when the directory comes first the object replaces it as "best", but the
    // directory entry stays on its input and is emitted next, because "a/" sorts after "a". The result depends on the
    // drive order.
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

pub(super) fn pending(name: &str) -> MetaCacheEntry {
    MetaCacheEntry { name: name.to_string(), listing_set: Some(Arc::new(1u8)), ..Default::default() }
}

/// An object entry whose xl.meta cannot be decoded.
pub(super) fn broken(name: &str) -> MetaCacheEntry {
    MetaCacheEntry { name: name.to_string(), metadata: vec![1, 2, 3], ..Default::default() }
}
