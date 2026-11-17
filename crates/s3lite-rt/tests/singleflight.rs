//! Behaviour of `s3lite_rt::singleflight::Group`.
use s3lite_rt::singleflight::Group;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Notify;

#[tokio::test]
async fn concurrent_calls_with_one_key_run_the_work_once_and_share_the_result() {
    let group = Arc::new(Group::<usize>::new());
    let runs = Arc::new(AtomicUsize::new(0));
    let gate = Arc::new(Notify::new());
    let mut tasks = Vec::new();
    for _ in 0..8 {
        let (group, runs, gate) = (group.clone(), runs.clone(), gate.clone());
        tasks.push(tokio::spawn(async move {
            group
                .work("k", || async {
                    gate.notified().await;
                    runs.fetch_add(1, Ordering::SeqCst) + 100
                })
                .await
        }));
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    gate.notify_one();
    for t in tasks {
        let (v, shared) = t.await.unwrap();
        assert_eq!(v, 100);
        assert!(shared);
    }
    assert_eq!(runs.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_finished_call_leaves_the_group_so_the_next_call_runs_again() {
    let group = Group::<u32>::new();
    let (a, shared_a) = group.work("k", || async { 1 }).await;
    let (b, shared_b) = group.work("k", || async { 2 }).await;
    assert_eq!((a, shared_a, b, shared_b), (1, false, 2, false));
}

#[tokio::test]
async fn different_keys_do_not_wait_for_each_other() {
    let group = Arc::new(Group::<u32>::new());
    let gate = Arc::new(Notify::new());
    let slow = {
        let (group, gate) = (group.clone(), gate.clone());
        tokio::spawn(async move { group.work("slow", || async move { gate.notified().await; 1 }).await })
    };
    tokio::time::sleep(Duration::from_millis(50)).await;
    let (v, shared) = group.work("fast", || async { 2 }).await;
    assert_eq!((v, shared), (2, false));
    gate.notify_one();
    assert_eq!(slow.await.unwrap().0, 1);
}

#[tokio::test]
async fn a_dropped_first_caller_hands_the_work_to_a_waiting_caller() {
    let group = Arc::new(Group::<&'static str>::new());
    let first = {
        let group = group.clone();
        tokio::spawn(async move { group.work("k", || std::future::pending::<&'static str>()).await })
    };
    tokio::time::sleep(Duration::from_millis(50)).await;
    let second = {
        let group = group.clone();
        tokio::spawn(async move { group.work("k", || async { "second" }).await })
    };
    tokio::time::sleep(Duration::from_millis(50)).await;
    first.abort();
    assert_eq!(second.await.unwrap().0, "second");
    // the group is clean again
    assert_eq!(group.work("k", || async { "third" }).await.0, "third");
}

#[tokio::test]
async fn a_dropped_only_caller_does_not_leave_a_stale_entry() {
    let group = Arc::new(Group::<u8>::new());
    let first = {
        let group = group.clone();
        tokio::spawn(async move { group.work("k", || std::future::pending::<u8>()).await })
    };
    tokio::time::sleep(Duration::from_millis(50)).await;
    first.abort();
    let _ = first.await;
    let (v, shared) = group.work("k", || async { 7 }).await;
    assert_eq!((v, shared), (7, false));
}

#[tokio::test]
async fn forget_lets_the_next_call_start_new_work() {
    let group = Arc::new(Group::<u32>::new());
    let gate = Arc::new(Notify::new());
    let slow = {
        let (group, gate) = (group.clone(), gate.clone());
        tokio::spawn(async move { group.work("k", || async move { gate.notified().await; 1 }).await })
    };
    tokio::time::sleep(Duration::from_millis(50)).await;
    group.forget("k");
    assert_eq!(group.work("k", || async { 2 }).await.0, 2);
    gate.notify_one();
    assert_eq!(slow.await.unwrap().0, 1);
}
