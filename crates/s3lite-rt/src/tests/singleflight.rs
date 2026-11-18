//! Duplicate call suppression.
use crate::singleflight::Group;
use futures::future::BoxFuture;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Notify;

/// The one `work` closure type: the work waits for `gate` and then yields `value`; a gate nobody opens is work that
/// never finishes.
fn start(group: &Arc<Group<u32>>, key: &'static str, gate: &Arc<Notify>, value: u32) -> tokio::task::JoinHandle<(u32, bool)> {
    let (group, gate) = (group.clone(), gate.clone());
    tokio::spawn(async move {
        let call: BoxFuture<'_, (u32, bool)> = group.work(key, move || async move {
            gate.notified().await;
            value
        });
        call.await
    })
}

/// Lets every spawned task run until it is waiting for something.
async fn settle() {
    tokio::time::sleep(Duration::from_secs(1)).await;
}

fn open() -> Arc<Notify> {
    let gate = Arc::new(Notify::new());
    gate.notify_one();
    gate
}

#[tokio::test(start_paused = true)]
async fn concurrent_calls_with_one_key_run_the_work_once_and_share_the_result() {
    let group = Arc::new(Group::new());
    let gate = Arc::new(Notify::new());
    let callers: Vec<_> = (0..8).map(|index| start(&group, "k", &gate, 100 + index)).collect();
    settle().await;
    gate.notify_one();
    let mut winners = Vec::new();
    for caller in callers {
        let (value, shared) = caller.await.expect("caller");
        assert!(shared, "every caller knows the call was shared");
        winners.push(value);
    }
    assert!(winners.windows(2).all(|pair| pair[0] == pair[1]), "one result for everybody: {winners:?}");
}

#[tokio::test(start_paused = true)]
async fn a_finished_call_leaves_the_group_so_the_next_call_runs_again() {
    let group = Arc::new(Group::new());
    let first = start(&group, "k", &open(), 1).await.expect("first");
    let second = start(&group, "k", &open(), 2).await.expect("second");
    assert_eq!((first, second), ((1, false), (2, false)));
}

#[tokio::test(start_paused = true)]
async fn different_keys_do_not_wait_for_each_other() {
    let group = Arc::new(Group::new());
    let gate = Arc::new(Notify::new());
    let slow = start(&group, "slow", &gate, 1);
    settle().await;
    assert_eq!(start(&group, "fast", &open(), 2).await.expect("fast"), (2, false));
    gate.notify_one();
    assert_eq!(slow.await.expect("slow").0, 1);
}

#[tokio::test(start_paused = true)]
async fn a_dropped_first_caller_hands_the_work_to_a_waiting_caller() {
    let group = Arc::new(Group::new());
    let never = Arc::new(Notify::new());
    let first = start(&group, "k", &never, 1);
    settle().await;
    let second = start(&group, "k", &open(), 2);
    settle().await;
    first.abort();
    assert_eq!(second.await.expect("second").0, 2);
    assert_eq!(start(&group, "k", &open(), 3).await.expect("third"), (3, false), "the group is clean again");
}

#[tokio::test(start_paused = true)]
async fn a_dropped_only_caller_does_not_leave_a_stale_entry() {
    let group = Arc::new(Group::new());
    let never = Arc::new(Notify::new());
    let first = start(&group, "k", &never, 1);
    settle().await;
    first.abort();
    let _ = first.await;
    assert_eq!(start(&group, "k", &open(), 7).await.expect("next"), (7, false));
}

#[tokio::test(start_paused = true)]
async fn forget_lets_the_next_call_start_new_work_and_the_old_call_still_finishes() {
    let group = Arc::new(Group::new());
    let gate = Arc::new(Notify::new());
    let slow = start(&group, "k", &gate, 1);
    settle().await;
    group.forget("k");
    assert_eq!(start(&group, "k", &open(), 2).await.expect("new work").0, 2);
    gate.notify_one();
    assert_eq!(slow.await.expect("old call").0, 1);
}
