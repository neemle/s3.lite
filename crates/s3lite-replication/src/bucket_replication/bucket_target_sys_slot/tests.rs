use super::BucketTargetSysSlot;
use crate::bucket_replication::object_doubles_tests::with_replication_state;
use crate::*;

#[test]
fn a_slot_nobody_filled_reports_every_endpoint_online_and_forgets_what_it_is_told() {
    let slot: Svc<dyn BucketTargetsHandle> = Svc::new();
    let endpoint = ::url::Url::parse("http://node1:9000").unwrap();
    assert!(!slot.is_offline(&endpoint));
    slot.mark_offline(&endpoint);
    assert!(!slot.is_offline(&endpoint));
}

#[tokio::test]
async fn a_filled_slot_remembers_the_endpoint_a_worker_reported_as_down() {
    let app = Box::leak(Box::new(AppState::new()));
    with_replication_state(app);
    let slot = &app.repl.bucket_target_sys;
    let endpoint = ::url::Url::parse("http://node1:9000").unwrap();

    assert!(!slot.is_offline(&endpoint), "an endpoint nobody probed yet is online");
    tokio::task::yield_now().await;
    slot.mark_offline(&endpoint);
    assert!(slot.is_offline(&endpoint), "the failure a worker reported is remembered for the next one");
}
