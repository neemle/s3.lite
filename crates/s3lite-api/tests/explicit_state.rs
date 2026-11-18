//! AppState step B, lane 1: the lifecycle gates read the state they are given, not a process-wide accessor. Each test
//! builds its own `AppState` (leaked: the handlers need `&'static`).
use s3lite_api::cmd::*;
use std::sync::atomic::Ordering;

fn fresh() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

#[test]
fn service_freeze_gate_is_per_state_and_counted() {
    let (a, b) = (fresh(), fresh());
    a.life.freeze_services();
    a.life.freeze_services();
    assert!(a.life.service_freeze.read().is_some());
    assert!(b.life.service_freeze.read().is_none(), "another state is not frozen");
    a.life.unfreeze_services();
    assert!(a.life.service_freeze.read().is_some(), "one unfreeze of two leaves the gate closed");
    a.life.unfreeze_services();
    assert!(a.life.service_freeze.read().is_none());
    assert_eq!(a.life.service_freeze_cnt.load(Ordering::SeqCst), 0);
}
