//! The wire form of the resync status of a site, as it is saved to the drives.

use s3lite_service_core::cmd::RESYNC_COMPLETED;
use s3lite_service_core::cmd::RESYNC_PENDING;
use s3lite_service_core::cmd::RESYNC_STARTED;
use crate::SiteResyncStatus;
fn status() -> SiteResyncStatus {
    let mut status = SiteResyncStatus { version: 1, status: RESYNC_STARTED, depl_id: "dep-2".to_string(), tot_buckets: 2, ..Default::default() };
    status.bucket_statuses.insert("photos".to_string(), RESYNC_COMPLETED);
    status.bucket_statuses.insert("tapes".to_string(), RESYNC_PENDING);
    status.resync_id = "resync-1".to_string();
    status.replicated_count = 7;
    status.bucket = "photos".to_string();
    status
}

#[test]
fn the_status_survives_the_trip() {
    let original = status();
    let bytes = original.marshal_msg(Vec::new()).unwrap();
    let mut back = SiteResyncStatus::default();
    assert!(back.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!(serde_json::to_value(&back).unwrap(), serde_json::to_value(&original).unwrap());
}

#[test]
fn a_status_that_is_cut_short_or_of_the_wrong_shape_is_refused() {
    let bytes = status().marshal_msg(Vec::new()).unwrap();
    for length in [0, 1, bytes.len() / 2, bytes.len() - 1] {
        assert!(SiteResyncStatus::default().unmarshal_msg(&bytes[..length]).is_err(), "{length} of {} bytes", bytes.len());
    }
    assert!(SiteResyncStatus::default().unmarshal_msg(&msgp::append_int64(Vec::new(), 1)).is_err());
    let mut wrong = msgp::append_map_header(Vec::new(), 1);
    wrong = msgp::append_string(wrong, "bkts");
    wrong = msgp::append_int64(wrong, 1);
    assert!(SiteResyncStatus::default().unmarshal_msg(&wrong).is_err());
}

#[test]
fn a_field_the_reader_does_not_know_is_skipped() {
    let mut bytes = msgp::append_map_header(Vec::new(), 2);
    bytes = msgp::append_string(bytes, "from-the-future");
    bytes = msgp::append_int64(bytes, 1);
    bytes = msgp::append_string(bytes, "tb");
    bytes = msgp::append_int(bytes, 5);
    let mut back = SiteResyncStatus::default();
    back.unmarshal_msg(&bytes).unwrap();
    assert_eq!(back.tot_buckets, 5);
}
