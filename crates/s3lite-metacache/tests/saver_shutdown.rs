//! The server can stop before its object layer was ever ready: the saver of the manager ends instead of polling on. A
//! binary of its own, because the stop is the process-wide shutdown.
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_metacache::MetacacheHost;
use s3lite_metacache::cmd::MetacacheManager;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

/// A host whose object layer never comes, counting how often it was asked.
#[derive(Default)]
struct NeverReady(AtomicUsize);

impl MetacacheHost for NeverReady {
    fn object_layer_ready(&self) -> bool {
        self.0.fetch_add(1, Ordering::SeqCst);
        false
    }
}

#[tokio::test(start_paused = true)]
async fn the_saver_stops_waiting_for_the_object_layer_on_shutdown() {
    let host = Arc::new(NeverReady::default());
    let manager = MetacacheManager::new(host.clone());
    manager.get_bucket(&Ctx::background(), "bucket").await;
    tokio::time::sleep(Duration::from_millis(3500)).await;
    let asked = host.0.load(Ordering::SeqCst);
    assert!(asked >= 3, "the saver waits, asking once a second: {asked}");

    GLOBAL_CONTEXT.cancel();
    tokio::time::sleep(Duration::from_secs(10)).await;
    assert_eq!(host.0.load(Ordering::SeqCst), asked, "nobody asks after the shutdown");
}
