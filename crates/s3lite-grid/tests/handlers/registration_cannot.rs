use s3lite_grid::internal::grid::*;
use s3lite_msgp as msgp;
use s3lite_ctx::Ctx;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use crate::subroute_assert::two_nodes;
use crate::assert_remote::{assert_local_registry, assert_lone_manager_has_no_targets, assert_manager_option_errors, assert_registration_refusals};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn registration_and_construction_refuse_what_cannot_work() {
    let (grid, local, _remote, _connection) = two_nodes().await;
    assert_registration_refusals(&local);
    assert_local_registry(&local);
    assert_manager_option_errors();
    assert_lone_manager_has_no_targets();
    grid.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[should_panic(expected = "CONN ping interval too low")]
async fn the_ping_interval_of_a_connection_cannot_be_set_below_one_second() {
    let grid = setup_test_grid(2).await.unwrap();
    let connection = grid.managers[0].connection(&grid.hosts[1]).unwrap();
    connection.debug_msg(DEBUG_SET_CONN_PING_DURATION, &[DebugArg::Duration(Duration::from_millis(10))]);
}
