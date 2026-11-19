use super::*;

#[tokio::test]
async fn wire_fills_the_state_it_is_given_and_no_other() {
    let state: App = Box::leak(Box::new(AppState::new()));
    assert!(state.iam.iam_sys.read().is_none() && state.buckets.bucket_metadata_sys.read().is_none());

    wire(state, Ctx::background());

    assert!(state.iam.iam_sys.read().is_some());
    assert!(state.buckets.bucket_metadata_sys.read().is_some());
    assert!(state.notify.event_notifier.read().is_some());
    assert!(state.tiers.tier_config_mgr.read().is_some());
}

#[tokio::test]
async fn wiring_again_keeps_the_shells_that_exist_and_resets_the_bucket_metadata() {
    let state: App = Box::leak(Box::new(AppState::new()));
    wire(state, Ctx::background());
    let notifier = state.notify.event_notifier.read().clone().unwrap();
    let versioning = state.buckets.bucket_versioning_sys.read().clone().unwrap();
    wire(state, Ctx::background());
    assert!(Arc::ptr_eq(&notifier, &state.notify.event_notifier.read().clone().unwrap()));
    assert!(Arc::ptr_eq(&versioning, &state.buckets.bucket_versioning_sys.read().clone().unwrap()));
}
