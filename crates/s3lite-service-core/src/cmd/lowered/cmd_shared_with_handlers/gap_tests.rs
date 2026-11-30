//! The bootstrap trace that has subscribers and the failures of the drives that the server cannot start with.
use super::*;
use crate::cmd::{AppState, StorageError};
use crate::admin_types;
use tokio_util::sync::CancellationToken;

#[tokio::test]
async fn the_steps_of_the_bootstrap_are_published_to_those_who_subscribed_to_them() {
    let state: &'static AppState = Box::leak(Box::new(AppState::new()));
    let (sender, mut receiver) = tokio::sync::mpsc::channel(8);
    state.tele.trace.subscribe(admin_types::TRACE_BOOTSTRAP, sender, CancellationToken::new(), None).unwrap();
    assert_eq!(bootstrap_trace(state, "a step", async { 7 }).await, 7);
    assert!(receiver.recv().await.unwrap().message.contains("a step"));
    bootstrap_trace_msg(state, "a message");
    assert!(receiver.recv().await.unwrap().message.contains("a message"));
}

#[test]
fn drives_that_all_fail_for_one_reason_that_no_start_can_survive_are_named_by_it() {
    for fatal in [StorageError::UnsupportedDisk, StorageError::DiskAccessDenied, StorageError::FileAccessDenied, StorageError::DiskNotDir, StorageError::FaultyDisk, StorageError::XLBackend] {
        let errors: Vec<Option<anyhow::Error>> = (0..4).map(|_| Some(anyhow::Error::new(fatal))).collect();
        assert!(s3lite_errkit::has(&check_disk_fatal_errs(&errors).expect("a fatal error"), &fatal), "{fatal:?}");
    }
    let mixed = vec![Some(anyhow::Error::new(StorageError::FaultyDisk)), None];
    assert!(check_disk_fatal_errs(&mixed).is_none());
}

#[test]
fn token_routing_rejects_unrepresentable_node_indices() {
    let above_max = i64::from(i32::MAX) + 1;
    let token = format!("healing-job{}{above_max}", s3lite_kernel::domain::kernel::pathjoin::get_key_separator());
    assert_eq!(parse_request_token(&token), (token.clone(), -1));
}

#[test]
fn metadata_of_a_helm_release_uses_the_chart_label_value() {
    let path = std::env::temp_dir().join(format!("s3lite-helm-labels-{}", uuid::Uuid::new_v4()));
    std::fs::write(&path, b"example.com/chart=\"other-1.0.0\"\nhelm.sh/chart=\"s3lite-5.3.1\"\n").unwrap();
    let detected = get_helm_version(path.to_str().unwrap());
    std::fs::remove_file(path).unwrap();
    assert_eq!(detected, "s3lite-5.3.1");
}
