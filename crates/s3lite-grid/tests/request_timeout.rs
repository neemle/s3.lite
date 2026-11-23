//! `ManagerOptions::SingleRequestTimeout`: the deadline of a single request whose context carries none. It is a
//! per manager option (it was the process-wide `GridEnv` hook), so several managers with different deadlines can
//! share one process.
use s3lite_ctx::Ctx;
use s3lite_grid::internal::grid::{
    Connection, TestGrid, connection, grid, setup_test_grid, setup_test_grid_with_request_timeout,
};
use s3lite_grid::internal::grid::handlers::{HANDLER_TEST, Requester};
use base64::Engine as _;
use std::sync::Arc;
use std::time::Duration;

async fn connect(grid: &TestGrid) -> Arc<Connection> {
    let (local, remote) = (grid.managers[0].clone(), grid.managers[1].clone());
    remote.register_single_handler(HANDLER_TEST, Arc::new(|payload: Vec<u8>| (Some(payload), None)), &[]).unwrap();
    let conn = local.connection(&grid.hosts[1]).unwrap();
    conn.wait_for_connect(Ctx::background()).await.unwrap();
    conn
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_request_without_a_deadline_uses_the_deadline_of_the_manager() {
    // an already expired deadline: a request without a deadline of its own can only fail, which makes the use of this
    // value observable without racing a timer
    let grid = setup_test_grid_with_request_timeout(2, Some(Duration::from_nanos(1))).await.unwrap();
    let connection = connect(&grid).await;

    let started = std::time::Instant::now();
    let error = connection.request(Ctx::background(), HANDLER_TEST, b"no deadline").await.unwrap_err();
    assert!(error.to_string().contains("deadline exceeded"), "{}", error);
    assert!(started.elapsed() < Duration::from_secs(5), "the 60 s default was used: {:?}", started.elapsed());

    // a deadline of the caller's own is never replaced by the manager's
    let ok = connection.request(Ctx::background().with_timeout(Duration::from_secs(20)), HANDLER_TEST, b"own deadline").await.unwrap();
    assert_eq!(ok, b"own deadline");
    grid.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_default_deadline_lets_a_normal_request_through() {
    let grid = setup_test_grid(2).await.unwrap();
    let connection = connect(&grid).await;
    let ok = connection.request(Ctx::background(), HANDLER_TEST, b"default").await.unwrap();
    assert_eq!(ok, b"default");
    grid.cleanup();
}
