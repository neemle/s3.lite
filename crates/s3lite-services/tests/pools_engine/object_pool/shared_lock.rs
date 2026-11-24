//! The background routine of the shared lock (the leader lock of the server) when its context ends.
use super::fixture::TestServer;
use crate::env::*;
use s3lite_ctx::Ctx;
use std::sync::Arc;
use std::time::Duration;

/// A routine that cannot take its lock gives up when its context ends. Before, it asked for the lock again without end: the
/// request fails at once for a context that is done, and nothing in the loop waits, so a thread of the runtime was lost to it
/// for good and a server that was stopped never finished. The routine runs on a thread of its own here, so that a routine
/// that does not end fails the test instead of keeping it from ending.
#[tokio::test(flavor = "multi_thread")]
async fn the_routine_of_a_shared_lock_that_is_held_by_another_ends_when_its_context_ends() {
    let server = TestServer::start("shared-lock-stop").await;
    let objects = server.objects();
    let name = "held-elsewhere.lock";
    let holder = objects.new_ns_lock(objects.sys_dirs().meta(), &[name]);
    let held = holder.get_lock(&Ctx::background(), &new_shared_lock_timeout()).await.expect("the lock is free");

    let (sender, receiver) = tokio::sync::mpsc::channel(1);
    let lock = SharedLock { lock_context: sender, lock_context_rx: Arc::new(tokio::sync::Mutex::new(receiver)), timeout: new_shared_lock_timeout() };
    let ctx = Ctx::background().child();
    let (done, finished) = std::sync::mpsc::channel();
    let (routine_ctx, layer, runtime) = (ctx.clone(), objects.clone(), tokio::runtime::Handle::current());
    std::thread::spawn(move || {
        runtime.block_on(lock.background_routine(routine_ctx, layer, name.to_string()));
        let _ = done.send(());
    });

    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(finished.try_recv().is_err(), "the routine waits for a lock that another holds");
    ctx.cancel();
    let ended = tokio::task::spawn_blocking(move || finished.recv_timeout(Duration::from_secs(60)).is_ok()).await.expect("the wait for the routine");
    holder.unlock_exclusive(held);
    assert!(ended, "the routine did not end within a minute of its context");
}

/// A routine that holds its lock and has handed the lock context to the channel (a buffer of one, nobody reads it) waits in its
/// select for one of three things; the end of its own context is the one that ends it. Nothing here depends on a clock: the
/// test cancels when the channel is full, which is when the lock is taken and sent.
#[tokio::test(flavor = "multi_thread")]
async fn the_routine_of_a_shared_lock_that_holds_it_ends_when_its_context_ends() {
    let server = TestServer::start("shared-lock-held").await;
    let objects = server.objects();
    let (sender, receiver) = tokio::sync::mpsc::channel(1);
    let lock = Arc::new(SharedLock { lock_context: sender, lock_context_rx: Arc::new(tokio::sync::Mutex::new(receiver)), timeout: new_shared_lock_timeout() });
    let ctx = Ctx::background().child();
    let (done, finished) = std::sync::mpsc::channel();
    let (routine_lock, routine_ctx, runtime) = (lock.clone(), ctx.clone(), tokio::runtime::Handle::current());
    std::thread::spawn(move || {
        runtime.block_on(routine_lock.background_routine(routine_ctx, objects, "held-here.lock".to_string()));
        let _ = done.send(());
    });
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    while lock.lock_context.capacity() != 0 {
        assert!(std::time::Instant::now() < deadline, "the lock was not taken within a minute");
        tokio::task::yield_now().await;
    }
    ctx.cancel();
    let ended = tokio::task::spawn_blocking(move || finished.recv_timeout(Duration::from_secs(60)).is_ok()).await.expect("the wait for the routine");
    assert!(ended, "the routine did not end within a minute of its context");
}
