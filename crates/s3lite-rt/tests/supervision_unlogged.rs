//! Without an installed sink the panics go to the standard error and the loop is restarted all the same.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use s3lite_rt::supervisor::spawn_supervised;
use tokio_util::sync::CancellationToken;

#[tokio::test(start_paused = true)]
async fn a_loop_is_restarted_without_a_sink() {
    let runs = Arc::new(AtomicUsize::new(0));
    let counted = runs.clone();
    let handle = spawn_supervised("unlogged", CancellationToken::new(), move || {
        let first = counted.fetch_add(1, Ordering::SeqCst) == 0;
        async move { assert!(!first, "the first run fails") }
    });
    handle.await.expect("the loop ends");
    assert_eq!(runs.load(Ordering::SeqCst), 2);
}
