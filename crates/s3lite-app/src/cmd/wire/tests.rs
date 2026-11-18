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
