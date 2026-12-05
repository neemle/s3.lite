//! The aliveness check of a stream's mux server counts whole seconds since the last ping of the client. These tests hand it the
//! last ping they want instead of reading the wall clock: a second that turns between two reads would flip the verdict.
use super::closed_mux_tests::mux_with;
use crate::internal::grid::DEBUG_SHUTDOWN;
use crate::transport_tests::support::server_side;
use s3lite_time::Timestamp;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

#[tokio::test(start_paused = true)]
async fn a_client_that_is_heard_keeps_its_mux_and_one_that_went_silent_loses_it() {
    let (manager, connection) = server_side();
    let server = Arc::new(mux_with(connection, None)); // the client pings every second
    // a ping stamped an hour ahead of the clock: whatever second it is, the client was heard just now
    server.last_ping.store(Timestamp::now().timestamp() + 3600, Ordering::SeqCst);
    let check = tokio::spawn({
        let server = server.clone();
        async move { server.check_remote_alive().await }
    });
    tokio::time::sleep(Duration::from_secs(10)).await; // ten checks pass
    assert!(!check.is_finished(), "the check goes on while the client is heard");
    assert!(!server.ctx.is_cancelled(), "a client that is heard keeps its mux");
    // nothing was heard of the client since the epoch: the next check gives up on it
    server.last_ping.store(0, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_secs(2)).await;
    check.await.expect("the check ended by itself");
    assert!(server.ctx.is_cancelled(), "the mux of a client that went silent is closed");
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}
