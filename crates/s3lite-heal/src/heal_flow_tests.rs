use crate::heal_object_layer_tests::{FormatOutcome, HealCall, HealObjectLayer};
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_time::Timestamp;
use s3lite_types::cmd::StorageError;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Notify, mpsc};

mod heal_flow_sites;
mod heal_flow_sequences;
mod heal_flow_workers;
use heal_flow_sites::{app, bucket, sequence, wait_until_task_releases, worker};

const HEAL_PROCESS_CASE: &str = "S3LITE_UNIT_HEAL_PROCESS_CASE";

#[test]
fn worker_settings_and_global_shutdown_are_isolated_from_other_unit_tests() {
    let executable = std::env::current_exe().unwrap();
    for (setting, expectation) in [("3", "3"), ("0", "4"), ("invalid", "default")] {
        let output = std::process::Command::new(&executable)
            .args(["--exact", "heal_flow_tests::check_worker_settings_and_shutdown"])
            .env("_S3LITE_HEAL_WORKERS", setting)
            .env(HEAL_PROCESS_CASE, expectation)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "worker setting {setting}: {}",
            String::from_utf8_lossy(&output.stdout)
        );
    }
}

#[tokio::test]
async fn check_worker_settings_and_shutdown() {
    let Ok(expectation) = std::env::var(HEAL_PROCESS_CASE) else {
        return;
    };
    let expected = if expectation == "default" {
        let available = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
        if available < 2 { 4 } else { available / 2 }
    } else {
        expectation.parse().unwrap()
    };
    assert_eq!(new_heal_routine().workers, expected);

    let queue = new_mrf_state();
    let pending = queue.next_operation();
    tokio::pin!(pending);
    assert!(futures::poll!(&mut pending).is_pending());
    s3lite_kernel::domain::kernel::global_context::cancel_global_context();
    assert!(pending.await.is_none(), "shutdown wakes an empty MRF queue");
}
