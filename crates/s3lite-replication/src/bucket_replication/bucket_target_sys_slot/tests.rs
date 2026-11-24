use super::BucketTargetSysSlot;
use crate::*;

#[test]
fn a_slot_nobody_filled_reports_every_endpoint_online_and_forgets_what_it_is_told() {
    let slot: Svc<dyn BucketTargetsHandle> = Svc::new();
    let endpoint = ::url::Url::parse("http://node1:9000").unwrap();
    assert!(!slot.is_offline(&endpoint));
    slot.mark_offline(&endpoint);
    assert!(!slot.is_offline(&endpoint));
}
