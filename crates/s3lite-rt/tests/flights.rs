//! Calls for one key that share one run, and reads of an exact length.

use std::io::ErrorKind;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use s3lite_rt::bounded::read_exact_vec;
use s3lite_rt::singleflight::Group;
use tokio::sync::Notify;

#[tokio::test]
async fn callers_of_one_key_share_one_run() {
    let group = Group::<usize>::new();
    let runs = AtomicUsize::new(0);
    let entered = Notify::new();
    let release = Notify::new();
    let first = group.work("key", || async {
        entered.notify_one();
        release.notified().await;
        runs.fetch_add(1, Ordering::SeqCst) + 1
    });
    let second = async {
        entered.notified().await;
        let joined = group.work("key", || async { 99 });
        release.notify_one();
        joined.await
    };
    let (first, second) = tokio::join!(first, second);
    assert_eq!((first, second), ((1, true), (1, true)));
    // the run is over: the next call starts anew and is alone
    assert_eq!(group.work("key", || async { 2 }).await, (2, false));
}

#[tokio::test]
async fn a_forgotten_or_abandoned_run_is_not_joined() {
    let group = Arc::new(Group::<usize>::default());
    let entered = Arc::new(Notify::new());
    let (held, inside) = (group.clone(), entered.clone());
    let running = tokio::spawn(async move {
        let forever = held.work("key", || async {
            inside.notify_one();
            std::future::pending::<usize>().await
        });
        forever.await
    });
    entered.notified().await;
    group.forget("key");
    assert_eq!(group.work("key", || async { 1 }).await, (1, false));
    running.abort();
    assert!(running.await.expect_err("aborted").is_cancelled());
    assert_eq!(group.work("key", || async { 2 }).await, (2, false));
}

#[test]
fn an_exact_length_is_read_or_refused() {
    let data = vec![7u8; 40_000];
    let mut source = data.as_slice();
    assert_eq!(read_exact_vec(&mut source, 39_999).expect("all of it"), data[1..]);
    let refused = read_exact_vec(&mut source, 2).expect_err("one byte is left");
    assert_eq!(refused.kind(), ErrorKind::UnexpectedEof);
}
