//! `LocalDrives`: the registry of the drives of this node (the endpoint map and the pool / set / drive matrix).
use crate::common::FakeStorage;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_ports::cmd::{DrivePos, LocalDrives};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::cmd::Endpoint;
use std::collections::HashMap;
use std::sync::Arc;

fn drive(name: &str) -> Arc<dyn StorageAPI> {
    Arc::new(FakeStorage::new(name))
}

fn position(pool: usize, set: usize, drive: usize) -> DrivePos {
    DrivePos { pool, set, drive }
}

/// The endpoint of `drive` as the server pools number it.
fn endpoint_of(drive: &Arc<dyn StorageAPI>, pool: i32, set: i32, disk: i32) -> Endpoint {
    Endpoint { pool_idx: pool.try_into().unwrap(), set_idx: set.try_into().unwrap(), disk_idx: disk.try_into().unwrap(), ..drive.endpoint() }
}

#[test]
fn an_empty_registry_knows_no_drive() {
    let drives = LocalDrives::new();
    let storage_api = drive("/mnt/d0");
    assert!(drives.snapshot().is_empty());
    assert!(drives.get("/mnt/d0").is_none());
    assert!(!drives.contains("/mnt/d0"));
    assert!(drives.via_endpoint(&storage_api.endpoint()).is_none());
    assert!(drives.at(position(0, 0, 0)).is_none());
}

#[test]
fn registering_without_the_matrix_fills_only_the_map() {
    let drives = LocalDrives::new();
    let storage_api = drive("/mnt/d0");
    drives.register(position(0, 0, 0), &storage_api, false);
    assert!(drives.contains("/mnt/d0"));
    assert_eq!(drives.get("/mnt/d0").unwrap().string(), "/mnt/d0");
    assert_eq!(drives.snapshot().len(), 1);
    assert_eq!(drives.via_endpoint(&storage_api.endpoint()).unwrap().string(), "/mnt/d0", "without a matrix the map answers");
    assert!(drives.at(position(0, 0, 0)).is_none());
}

#[test]
fn the_matrix_answers_local_callers_once_it_is_sized() {
    let drives = LocalDrives::new();
    drives.reset(&[(2, 3), (1, 4)]);
    let (first, last) = (drive("/mnt/first"), drive("/mnt/last"));
    assert!(drives.at(position(0, 1, 2)).is_none(), "every slot starts empty");

    drives.register(position(0, 0, 0), &first, true);
    drives.register(position(1, 0, 3), &last, true);
    assert_eq!(drives.at(position(0, 0, 0)).unwrap().string(), "/mnt/first");
    assert_eq!(drives.at(position(1, 0, 3)).unwrap().string(), "/mnt/last");
    assert_eq!(drives.snapshot().len(), 2);

    // the matrix is populated: the endpoint's own place decides, whatever the map holds
    assert_eq!(drives.via_endpoint(&endpoint_of(&last, 1, 0, 3)).unwrap().string(), "/mnt/last");
    assert!(drives.via_endpoint(&endpoint_of(&last, 1, 0, 2)).is_none(), "an empty slot");
    assert!(drives.via_endpoint(&endpoint_of(&last, 5, 0, 0)).is_none(), "a pool the matrix does not have");
    assert!(drives.via_endpoint(&endpoint_of(&last, 1, 7, 0)).is_none(), "a set the matrix does not have");
    assert!(drives.via_endpoint(&endpoint_of(&last, 1, 0, 9)).is_none(), "a drive the matrix does not have");
    assert!(drives.via_endpoint(&endpoint_of(&last, -1, 0, 0)).is_none(), "a negative index is no place");
}

#[test]
fn a_place_outside_the_matrix_is_left_alone() {
    let drives = LocalDrives::new();
    drives.reset(&[(1, 2)]);
    let storage_api = drive("/mnt/lost");
    drives.register(position(0, 0, 5), &storage_api, true);
    drives.register(position(0, 3, 0), &storage_api, true);
    drives.register(position(4, 0, 0), &storage_api, true);
    assert!(drives.contains("/mnt/lost"), "the map has the drive anyway");
    assert!(drives.at(position(0, 0, 0)).is_none() && drives.at(position(0, 0, 1)).is_none());
    assert!(drives.at(position(0, 0, 5)).is_none() && drives.at(position(0, 3, 0)).is_none() && drives.at(position(4, 0, 0)).is_none());
}

#[test]
fn register_endpoint_fills_the_map_and_the_place_the_endpoint_names() {
    let drives = LocalDrives::new();
    drives.reset(&[(1, 2)]);
    let storage_api = drive("/mnt/d1");
    drives.register_endpoint(&endpoint_of(&storage_api, 0, 0, 1), &storage_api);
    assert!(drives.contains("/mnt/d1"));
    assert_eq!(drives.at(position(0, 0, 1)).unwrap().string(), "/mnt/d1");

    let stray = drive("/mnt/stray");
    drives.register_endpoint(&endpoint_of(&stray, 3, 0, 0), &stray);
    assert!(drives.contains("/mnt/stray"), "an endpoint outside the matrix still reaches the map");
    assert_eq!(drives.snapshot().len(), 2);
}

#[test]
fn reset_empties_the_map_and_replace_map_swaps_it() {
    let drives = LocalDrives::new();
    let (test_drive, other_drive) = (drive("/mnt/a"), drive("/mnt/b"));
    drives.register(position(0, 0, 0), &test_drive, false);
    drives.reset(&[(1, 1)]);
    assert!(drives.snapshot().is_empty());

    let mut map: HashMap<String, Arc<dyn StorageAPI>> = HashMap::new();
    map.insert("/mnt/b".to_string(), other_drive);
    drives.replace_map(map);
    assert!(drives.contains("/mnt/b") && !drives.contains("/mnt/a"));
}

#[test]
fn registries_are_independent() {
    let (one, two) = (LocalDrives::new(), LocalDrives::new());
    one.register(position(0, 0, 0), &drive("/mnt/a"), false);
    assert_eq!(one.snapshot().len(), 1);
    assert!(two.snapshot().is_empty());
}
