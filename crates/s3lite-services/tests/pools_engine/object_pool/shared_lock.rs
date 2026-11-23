//! The background routine of the shared lock (the leader lock of the server) when its context ends.
use super::fixture::TestServer;
use s3lite_bucket_rules::internal::bucket::object::lock;
use s3lite_erasure::env::EngineHost;
use s3lite_metacache::host::MetacacheHost;
use s3lite_ports::ports::locking::{NetLocker, RWLocker};
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_service_core::cmd::{SharedLock, done, runtime};
use s3lite_service_core::cmd::pools_types::new_shared_lock_timeout;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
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
