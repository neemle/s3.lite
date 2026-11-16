//! `ManagerOptions::SingleRequestTimeout`: the deadline of a single request whose context carries none. It is a
//! per manager option (it was the process-wide `GridEnv` hook), so several managers with different deadlines can
//! share one process.
use s3lite_ctx::Ctx;
use s3lite_grid::internal::grid::*;
use std::sync::Arc;
use std::time::Duration;

async fn connect(grid: &TestGrid) -> Arc<Connection> {
    let (local, remote) = (grid.Managers[0].clone(), grid.Managers[1].clone());
    remote.RegisterSingleHandler(handlerTest, Arc::new(|p: Vec<u8>| (Some(p), None)), &[]).unwrap();
    let conn = local.Connection(&grid.Hosts[1]).unwrap();
    conn.WaitForConnect(Ctx::background()).await.unwrap();
    conn
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_request_without_a_deadline_uses_the_deadline_of_the_manager() {
    // an already expired deadline: a request without a deadline of its own can only fail, which makes the use of this
    // value observable without racing a timer
    let grid = SetupTestGridWithRequestTimeout(2, Some(Duration::from_nanos(1))).await.unwrap();
    let conn = connect(&grid).await;

    let started = std::time::Instant::now();
    let err = conn.Request(Ctx::background(), handlerTest, b"no deadline").await.unwrap_err();
    assert!(err.to_string().contains("deadline exceeded"), "{}", err);
    assert!(started.elapsed() < Duration::from_secs(5), "the 60 s default was used: {:?}", started.elapsed());

    // a deadline of the caller's own is never replaced by the manager's
    let ok = conn.Request(Ctx::background().with_timeout(Duration::from_secs(20)), handlerTest, b"own deadline").await.unwrap();
    assert_eq!(ok, b"own deadline");
    grid.Cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_default_deadline_lets_a_normal_request_through() {
    let grid = SetupTestGrid(2).await.unwrap();
    let conn = connect(&grid).await;
    let ok = conn.Request(Ctx::background(), handlerTest, b"default").await.unwrap();
    assert_eq!(ok, b"default");
    grid.Cleanup();
}
