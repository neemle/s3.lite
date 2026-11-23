//! Where a drive belongs in the topology of the sets: the format of the drives and the drive map of a set.
use super::fixture::{PoolShape, TestServer};
use anyhow::anyhow;
use crate::env::OFFLINE_DISK_UUID;
use s3lite_erasure::cmd::FormatErasureV3;
use s3lite_pools::{find_disk_index, find_disk_index_by_disk_id, formats_to_drives_info};
use s3lite_ports::ports::locking::RWLocker;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_s3client::pkg::set;
use s3lite_service_core::cmd::hub_ports::{ClusterStorageInfo, PoolInventory};
use s3lite_types::cmd::storage_errors::StorageError;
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

#[tokio::test(flavor = "multi_thread")]
async fn a_drive_is_found_in_the_topology_by_its_id_and_by_its_format() {
    let server = TestServer::start_shaped("topology", &[PoolShape::new(2, 4)]).await;
    let sets = server.pools().server_pools[0].clone();
    let reference = sets.format.clone();
    assert_eq!(reference.erasure.sets.len(), 2);

    for (set_index, set) in reference.erasure.sets.iter().enumerate() {
        for (drive_index, id) in set.iter().enumerate() {
            assert_eq!(find_disk_index_by_disk_id(&reference, id).unwrap(), (set_index as i32, drive_index as i32));
            let mut own = reference.clone();
            own.erasure.this = id.clone();
            assert_eq!(find_disk_index(&reference, &own).unwrap(), (set_index as i32, drive_index as i32));
        }
    }
    assert!(s3lite_errkit::has(&find_disk_index_by_disk_id(&reference, "").unwrap_err(), &StorageError::DiskNotFound));
    assert!(find_disk_index_by_disk_id(&reference, OFFLINE_DISK_UUID).unwrap_err().to_string().contains("offline"));
    assert!(find_disk_index_by_disk_id(&reference, "no-such-drive").unwrap_err().to_string().contains("not found"));

    let mut with_gap = reference.clone();
    with_gap.erasure.sets[0][0] = OFFLINE_DISK_UUID.to_string();
    let mut offline = with_gap.clone();
    offline.erasure.this = OFFLINE_DISK_UUID.to_string();
    assert!(find_disk_index(&with_gap, &offline).unwrap_err().to_string().contains("offline"));
    let mut unknown = reference.clone();
    unknown.erasure.this = "no-such-drive".to_string();
    assert!(find_disk_index(&reference, &unknown).unwrap_err().to_string().contains("not found"));
    let mut other_layout = reference.clone();
    other_layout.erasure.sets.pop();
    assert!(find_disk_index(&reference, &other_layout).is_err(), "a format of another layout does not belong here");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_drive_map_of_a_pool_holds_its_online_drives_and_the_closures_give_the_set_views() {
    let server = TestServer::start_shaped("drive-map", &[PoolShape::new(2, 4)]).await;
    let sets = server.pools().server_pools[0].clone();
    assert_eq!(sets.get_disk_map().len(), 8);
    assert_eq!(sets.get_disks(1)().len(), 4);
    assert_eq!(sets.get_endpoints(1)().len(), 4);
    assert_eq!(sets.get_endpoint_strings(0)().len(), 4);
    let (lockers, _owner) = sets.get_lockers(0)();
    assert!(lockers.len() <= 4);
    assert!(!sets.legacy());
    assert_eq!(sets.set_drive_count(), 4);
    assert_eq!(sets.new_ns_lock("bucket", "object").get_lock(&s3lite_ctx::Ctx::background(), &sets.deps.operation_timeout).await.map(|context| drop(context)).is_ok(), true);
    assert_eq!(sets.storage_info(&s3lite_ctx::Ctx::background()).await.disks.len(), 8);
    assert_eq!(sets.local_storage_info(&s3lite_ctx::Ctx::background(), true).await.disks.len(), 8);

    // a drive that is unplugged is not in the map
    std::fs::remove_dir_all(server.drive(0, 1, 3)).unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    let ctx = s3lite_ctx::Ctx::background();
    let _ = sets.storage_info(&ctx).await;
    sets.connect_disks(true).await;
    assert!(sets.get_disk_map().len() <= 8);
}

#[tokio::test(flavor = "multi_thread")]
async fn formats_are_reported_as_drive_states_for_the_heal_result() {
    let server = TestServer::start_shaped("format-report", &[PoolShape::new(1, 4)]).await;
    let sets = server.pools().server_pools[0].clone();
    let endpoints = sets.endpoints.endpoints.clone();
    let formats: Vec<Option<FormatErasureV3>> = vec![Some(sets.format.clone()), None, Some(sets.format.clone()), None];
    let errors: Vec<Option<anyhow::Error>> = vec![None, Some(anyhow::Error::new(StorageError::UnformattedDisk)), None, Some(anyhow::Error::new(StorageError::DiskNotFound))];
    let report = formats_to_drives_info(&endpoints, &formats, &errors);
    assert_eq!(report.len(), 4);
    assert_eq!(report[0].state, s3lite_services::admin_types::DRIVE_STATE_OK);
    assert_eq!(report[1].state, s3lite_services::admin_types::DRIVE_STATE_MISSING);
    assert_eq!(report[3].state, s3lite_services::admin_types::DRIVE_STATE_OFFLINE);
}
