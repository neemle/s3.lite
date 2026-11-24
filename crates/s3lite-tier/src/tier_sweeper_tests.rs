//! The sweeper of a transitioned object: whether the remote copy is to be removed once the version is overwritten or deleted.
use s3lite_bucket_rules::internal::bucket::lifecycle;
use crate::{AppState, ObjSweeper};

fn transitioned(edit: impl FnOnce(&mut ObjSweeper)) -> ObjSweeper {
    let mut sweeper = ObjSweeper { bucket: "b".to_string(), object: "o".to_string(), transition_status: lifecycle::TRANSITION_COMPLETE.to_string(), remote_object: "remote".to_string(), ..Default::default() };
    edit(&mut sweeper);
    sweeper
}

#[test]
fn a_remote_copy_is_removed_unless_the_bucket_keeps_versions_and_no_version_is_named() {
    assert!(transitioned(|_| {}).should_remove_remote_object().1, "an unversioned bucket");
    assert!(transitioned(|sweeper| {
        sweeper.versioned = true;
        sweeper.suspended = true;
    })
    .should_remove_remote_object()
    .1, "a suspended one");
    assert!(transitioned(|sweeper| {
        sweeper.versioned = true;
        sweeper.version_id = "v1".to_string();
    })
    .should_remove_remote_object()
    .1, "a named version");
    assert!(!transitioned(|sweeper| sweeper.versioned = true).should_remove_remote_object().1, "a delete marker is added and the version stays");
    assert!(!transitioned(|sweeper| sweeper.transition_status.clear()).should_remove_remote_object().1, "an object that was never transitioned");
}

#[test]
fn a_sweep_without_an_expiry_state_has_nowhere_to_queue_the_entry() {
    let app = AppState::new();
    transitioned(|_| {}).sweep(&app.ilm);
}
