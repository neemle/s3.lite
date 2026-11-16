//! `LocalDrives`: the registry of the drives of this node that replaced `globalLocalDrivesMap`,
//! `globalLocalSetDrives` and `globalLocalDrivesMu`. Real drives, no process state: two registries never see each
//! other's drives.
use super::common::*;
use s3lite_ports::cmd::{DrivePos, LocalDrives};
use s3lite_ports::ports::storage::StorageAPI;
use std::collections::HashMap;
use std::sync::Arc;

fn pos(set: usize, drive: usize) -> DrivePos {
    DrivePos { pool: 0, set, drive }
}

#[test]
fn an_empty_registry_has_no_drive() {
    let drives = LocalDrives::new();
    let d = open_drive("ld-empty", 0);
    assert!(drives.snapshot().is_empty());
    assert!(!drives.contains(&d.api().Endpoint().String()));
    assert!(drives.get(&d.api().Endpoint().String()).is_none());
    assert!(drives.via_endpoint(&d.api().Endpoint()).is_none());
}

#[test]
fn register_without_a_set_matrix_fills_only_the_map() {
    let drives = LocalDrives::new();
    let d = open_drive("ld-map", 0);
    drives.register(pos(0, 0), &d.api(), false);
    let key = d.api().Endpoint().String();
    assert!(drives.contains(&key));
    assert_eq!(drives.snapshot().len(), 1);
    assert_eq!(drives.get(&key).unwrap().Endpoint().String(), key);
    // no set matrix: a local caller is answered from the map
    assert_eq!(drives.via_endpoint(&d.api().Endpoint()).unwrap().Endpoint().String(), key);
    assert!(drives.set_drives.read().is_empty());
}

#[test]
fn register_in_distributed_mode_fills_the_set_matrix_and_the_matrix_answers_local_callers() {
    let drives = LocalDrives::new();
    // one pool, one set, two drives; the drives of open_drive sit at set 0, drive 0 and 1
    *drives.set_drives.write() = vec![vec![vec![None, None]]];
    let d0 = open_drive("ld-dist", 0);
    let d1 = open_drive("ld-dist", 1);
    assert!(drives.at(pos(0, 1)).is_none(), "a position nothing registered at is empty");
    drives.register(pos(0, 0), &d0.api(), true);
    drives.register(pos(0, 1), &d1.api(), true);

    assert_eq!(drives.snapshot().len(), 2);
    assert_eq!(drives.at(pos(0, 1)).unwrap().Endpoint().String(), d1.api().Endpoint().String());
    // the matrix is populated: via_endpoint indexes it by the endpoint's pool / set / drive position
    let via = drives.via_endpoint(&d1.api().Endpoint()).expect("matrix hit");
    assert_eq!(via.Endpoint().String(), d1.api().Endpoint().String());
}

#[test]
fn replace_map_swaps_the_whole_map() {
    let drives = LocalDrives::new();
    let (a, b) = (open_drive("ld-replace", 0), open_drive("ld-replace", 1));
    drives.register(pos(0, 0), &a.api(), false);
    let mut m: HashMap<String, Arc<dyn StorageAPI>> = HashMap::new();
    m.insert(b.api().Endpoint().String(), b.api());
    drives.replace_map(m);
    assert!(!drives.contains(&a.api().Endpoint().String()));
    assert!(drives.contains(&b.api().Endpoint().String()));
}

#[test]
fn registries_are_independent() {
    let (one, two) = (LocalDrives::new(), LocalDrives::new());
    let d = open_drive("ld-indep", 0);
    one.register(pos(0, 0), &d.api(), false);
    assert_eq!(one.snapshot().len(), 1);
    assert!(two.snapshot().is_empty());
}
