//! The cache of IAM is read by every request and written by the IAM calls: a reader or writer that has to wait for the
//! lock of the other must not take a worker thread of the runtime away from the holder.
use crate::common::{ctx, user_request};
use crate::server::TestServer;
use std::time::Duration;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reader_waits_for_a_writer_that_holds_the_cache_without_blocking_the_runtime() {
    let server = TestServer::start("cache-reader").await;
    let iam = server.iam();
    iam.create_user(&ctx(), "alice", user_request("alice-secret-key")).await.unwrap();
    let store = iam.store();
    let cache = store.iam_storage_api.cache_lock().clone();

    let held = cache.write();
    let readers: Vec<_> = (0..4)
        .map(|_| {
            let iam = iam.clone();
            tokio::spawn(async move { iam.get_user(&ctx(), "alice").await.1 })
        })
        .collect();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(readers.iter().all(|reader| !reader.is_finished()), "the readers wait for the lock");
    drop(held);
    for reader in readers {
        assert!(reader.await.unwrap());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_writer_waits_for_a_reader_that_holds_the_cache() {
    let server = TestServer::start("cache-writer").await;
    let iam = server.iam();
    let store = iam.store();
    let cache = store.iam_storage_api.cache_lock().clone();

    let held = cache.read();
    let writer = tokio::spawn({
        let iam = iam.clone();
        async move { iam.create_user(&ctx(), "alice", user_request("alice-secret-key")).await.is_ok() }
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!writer.is_finished(), "the writer waits for the reader");
    drop(held);
    assert!(writer.await.unwrap());
    assert!(iam.get_user(&ctx(), "alice").await.1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reader_outside_any_runtime_waits_with_a_plain_lock() {
    let server = TestServer::start("cache-no-runtime").await;
    let iam = server.iam();
    let store = iam.store();
    let cache = store.iam_storage_api.cache_lock().clone();
    iam.create_user(&ctx(), "alice", user_request("alice-secret-key")).await.unwrap();

    let held = cache.write();
    let reader = std::thread::spawn({
        let store = store.clone();
        move || store.get_user("alice").1
    });
    std::thread::sleep(Duration::from_millis(100));
    drop(held);
    assert!(reader.join().unwrap());
}
