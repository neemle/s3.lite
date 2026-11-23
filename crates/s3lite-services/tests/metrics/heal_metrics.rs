//! What the background heal of a node reports: when it was last active and what it scanned, healed and failed to heal.
use s3lite_services::cmd::HealSlots;
use crate::support::{cluster, node, refresh};
use s3lite_service_core::cmd::heal_types::BackgroundHealView;
use s3lite_testkit::services_server::TestServer;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_services::admin_types;
use s3lite_time::Timestamp;
use std::time::Duration;

/// Gives the background heal of the node the activity of a heal that scanned, healed and failed some items.
pub fn record_heal_activity(server: &TestServer) {
    let root = s3lite_kernel::domain::kernel::objnames::SYS_RESERVED_BUCKET;
    let sequence = [format!("{root}/"), root.to_string(), format!("/{root}"), format!("/{root}/")]
        .iter()
        .find_map(|path| server.app.heal.background_heal_state().get_heal_sequence(path).0)
        .expect("the node runs a background heal");
    let mut state = sequence.mutex.write();
    state.last_heal_activity = Some(Timestamp::now() - Duration::from_secs(3));
    state.scanned_items_map.insert(admin_types::HEAL_ITEM_OBJECT, 5);
    state.scanned_items_map.insert(admin_types::HEAL_ITEM_BUCKET, 2);
    state.healed_items_map.insert(admin_types::HEAL_ITEM_OBJECT, 3);
    state.heal_failed_items_map.insert(admin_types::HEAL_ITEM_METADATA, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_cluster_endpoint_reports_the_background_heal_per_kind_of_item() {
    let server = node("metrics-heal").await;
    record_heal_activity(&server);
    refresh(&server);
    let exposition = cluster(&server).await;
    assert!(exposition.value("minio_heal_time_last_activity_nano_seconds", &[]) >= 3_000_000_000.0);
    assert_eq!(exposition.value("minio_heal_objects_total", &[("type", "object")]), 5.0);
    assert_eq!(exposition.value("minio_heal_objects_total", &[("type", "bucket")]), 2.0);
    assert_eq!(exposition.value("minio_heal_objects_heal_total", &[("type", "object")]), 3.0);
    assert_eq!(exposition.value("minio_heal_objects_errors_total", &[("type", "metadata")]), 1.0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_background_heal_that_did_nothing_yet_reports_nothing() {
    let server = node("metrics-heal-idle").await;
    let exposition = cluster(&server).await;
    assert!(!exposition.has("minio_heal_time_last_activity_nano_seconds") && !exposition.has("minio_heal_objects_total"));
}
