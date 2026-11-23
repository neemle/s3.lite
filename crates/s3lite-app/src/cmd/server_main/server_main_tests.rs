use crate::cmd::server_main::initialize_server::supervise;
use crate::cmd::BootError;
use anyhow::anyhow;
use crate::testkit::{Environment, RecordedExits};
use std::time::Duration;

#[tokio::test]
async fn a_stop_that_comes_during_the_boot_ends_the_command_with_the_status_of_the_stop() {
    let stopped = tokio::spawn(async { 7 });
    assert_eq!(supervise(std::future::pending(), stopped).await, 7);
}

#[tokio::test]
async fn a_boot_that_went_through_waits_for_the_stop() {
    let stopped = tokio::spawn(async {
        tokio::time::sleep(Duration::from_millis(20)).await;
        3
    });
    assert_eq!(supervise(async { Ok(()) }, stopped).await, 3);
}

#[tokio::test]
async fn a_boot_that_fails_is_reported_and_ends_the_command_with_status_one() {
    let environment = Environment::lock();
    let exits = RecordedExits::install(&environment);
    let never_stopped = tokio::spawn(std::future::pending::<i32>());
    let status = supervise(async { Err(BootError::fatal("Unable to start the server", anyhow!("no drives"))) }, never_stopped).await;
    assert_eq!(status, 1);
    assert_eq!(exits.codes(), vec![1]);
}
