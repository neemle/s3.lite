//! How a walk of the sets ends and what it hands to its caller: the cause of a stopped walk, the entries it sends, and
//! the drives of one set that are online and healing.
use super::set_health::SetHealth;
use super::walk_cancel::WalkCancel;
use super::walk_results::WalkResults;
use crate::*;
use s3lite_ctx::Ctx;
use std::sync::Arc;

fn walk() -> Arc<WalkCancel> {
    Arc::new(WalkCancel { ctx: Ctx::background().child(), cause: Default::default() })
}

#[test]
fn a_walk_stopped_without_an_error_ends_with_the_cancellation_of_the_context() {
    let cancel = walk();
    cancel.cancel(None);

    assert!(cancel.ctx.is_cancelled());
    let cause = cancel.cause();
    assert!(s3lite_errkit::find::<_, s3lite_ctx::CtxError>(&cause).is_some(), "the walk was simply stopped: {cause:#}");
}

#[test]
fn the_first_error_that_stops_a_walk_is_the_cause_of_everything_that_waits_on_it() {
    let cancel = walk();
    cancel.cancel(Some(anyhow::anyhow!("the drive fell over")));
    cancel.cancel(Some(anyhow::anyhow!("a second failure")));

    assert_eq!(cancel.cause().to_string(), "the drive fell over", "a later failure does not replace the reason the walk ended");
    assert!(cancel.ctx.is_cancelled());
}

#[test]
fn an_online_drive_that_is_healing_is_counted_as_online_and_as_healing() {
    let mut health = SetHealth::default();

    assert_eq!(health.add_drive(false), 0, "a drive that is not healing adds nothing to the healing count");
    assert_eq!(health.add_drive(true), 1);
    assert_eq!((health.online, health.healing), (2, 1));
}

fn results(capacity: usize) -> (WalkResults, tokio::sync::mpsc::Receiver<ItemOrErr<ObjectInfo>>, Arc<WalkCancel>, Ctx) {
    let (out, got) = tokio::sync::mpsc::channel(capacity);
    let cancel = walk();
    let parent = Ctx::background().child();
    (WalkResults { results: out, parent_ctx: parent.clone(), cancel: cancel.clone() }, got, cancel, parent)
}

#[tokio::test]
async fn an_entry_of_a_walk_that_is_running_reaches_the_caller() {
    let (results, mut got, _cancel, _parent) = results(1);

    assert!(results.send(ObjectInfo { name: "a/b.txt".to_string(), ..Default::default() }).await);

    let entry = got.recv().await.unwrap();
    assert_eq!(entry.item.name, "a/b.txt");
    assert!(entry.err.is_none());
}

#[tokio::test]
async fn an_error_sent_to_the_caller_of_a_walk_carries_no_entry() {
    let (results, mut got, _cancel, _parent) = results(1);

    results.send_err(anyhow::anyhow!("the listing ended")).await;

    let entry = got.recv().await.unwrap();
    assert_eq!(entry.item.name, "");
    assert_eq!(entry.err.unwrap().to_string(), "the listing ended");
}

#[tokio::test]
async fn an_error_is_dropped_rather_than_blocking_a_walk_whose_caller_is_gone() {
    let (results, mut got, _cancel, parent) = results(1);
    results.results.try_send(ItemOrErr::<ObjectInfo> { item: ObjectInfo::default(), err: None }).unwrap();
    parent.cancel();

    results.send_err(anyhow::anyhow!("the listing ended")).await;

    assert!(got.try_recv().unwrap().err.is_none(), "the entry that was already queued is all the caller gets");
    assert!(got.try_recv().is_err(), "the error of a walk nobody waits for is dropped instead of blocking it");
}

#[tokio::test]
async fn an_entry_of_a_walk_that_was_cancelled_is_answered_with_the_cause_of_the_walk() {
    let (results, mut got, cancel, _parent) = results(1);
    results.results.try_send(ItemOrErr::<ObjectInfo> { item: ObjectInfo { name: "a/b.txt".to_string(), ..Default::default() }, err: None }).unwrap();
    cancel.cancel(Some(anyhow::anyhow!("the drive fell over")));

    let (sent, drained) = tokio::join!(
        results.send(ObjectInfo { name: "a/c.txt".to_string(), ..Default::default() }),
        async {
            let queued = got.recv().await.unwrap();
            let answer = got.recv().await.unwrap();
            (queued, answer)
        }
    );

    assert!(!sent, "the walk was over, so the entry was not accepted");
    assert_eq!(drained.0.item.name, "a/b.txt", "what the caller had already queued is still delivered");
    assert_eq!(drained.1.item.name, "", "a cancelled walk sends no object");
    assert_eq!(drained.1.err.unwrap().to_string(), "the drive fell over", "the caller is told why the walk ended");
}