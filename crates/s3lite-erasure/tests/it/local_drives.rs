//! `LocalDrives`: the registry of the drives of this node that replaced `globalLocalDrivesMap`,
//! `globalLocalSetDrives` and `globalLocalDrivesMu`. Real drives, no process state: two registries never see each
//! other's drives.
use crate::common::open_drive;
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
    let drive = open_drive("ld-empty", 0);
    assert!(drives.snapshot().is_empty());
    assert!(!drives.contains(&drive.api().endpoint().string()));
    assert!(drives.get(&drive.api().endpoint().string()).is_none());
    assert!(drives.via_endpoint(&drive.api().endpoint()).is_none());
}

#[test]
fn register_without_a_set_matrix_fills_only_the_map() {
    let drives = LocalDrives::new();
    let drive = open_drive("ld-map", 0);
    drives.register(pos(0, 0), &drive.api(), false);
    let key = drive.api().endpoint().string();
    assert!(drives.contains(&key));
    assert_eq!(drives.snapshot().len(), 1);
    assert_eq!(drives.get(&key).unwrap().endpoint().string(), key);
    // no set matrix: a local caller is answered from the map
    assert_eq!(drives.via_endpoint(&drive.api().endpoint()).unwrap().endpoint().string(), key);
    assert!(drives.at(pos(0, 0)).is_none());
}

#[test]
fn register_in_distributed_mode_fills_the_set_matrix_and_the_matrix_answers_local_callers() {
    let drives = LocalDrives::new();
    // one pool, one set, two drives; the drives of open_drive sit at set 0, drive 0 and 1
    drives.reset(&[(1, 2)]);
    let d0 = open_drive("ld-dist", 0);
    let d1 = open_drive("ld-dist", 1);
    assert!(drives.at(pos(0, 1)).is_none(), "a position nothing registered at is empty");
    drives.register(pos(0, 0), &d0.api(), true);
    drives.register(pos(0, 1), &d1.api(), true);

    assert_eq!(drives.snapshot().len(), 2);
    assert_eq!(drives.at(pos(0, 1)).unwrap().endpoint().string(), d1.api().endpoint().string());
    // the matrix is populated: via_endpoint indexes it by the endpoint's pool / set / drive position
    let via = drives.via_endpoint(&d1.api().endpoint()).expect("matrix hit");
    assert_eq!(via.endpoint().string(), d1.api().endpoint().string());
}

#[test]
fn replace_map_swaps_the_whole_map() {
    let drives = LocalDrives::new();
    let (drive, other_drive) = (open_drive("ld-replace", 0), open_drive("ld-replace", 1));
    drives.register(pos(0, 0), &drive.api(), false);
    let mut map: HashMap<String, Arc<dyn StorageAPI>> = HashMap::new();
    map.insert(other_drive.api().endpoint().string(), other_drive.api());
    drives.replace_map(map);
    assert!(!drives.contains(&drive.api().endpoint().string()));
    assert!(drives.contains(&other_drive.api().endpoint().string()));
}

#[test]
fn registries_are_independent() {
    let (one, two) = (LocalDrives::new(), LocalDrives::new());
    let drive = open_drive("ld-indep", 0);
    one.register(pos(0, 0), &drive.api(), false);
    assert_eq!(one.snapshot().len(), 1);
    assert!(two.snapshot().is_empty());
}

#[test]
fn reset_empties_the_map_and_sizes_the_set_matrix_to_the_pool_layout() {
    let drives = LocalDrives::new();
    let drive = open_drive("ld-reset", 0);
    drives.register(pos(0, 0), &drive.api(), false);
    assert_eq!(drives.snapshot().len(), 1);

    // two pools: 2 sets of 3 drives, 1 set of 4 drives
    drives.reset(&[(2, 3), (1, 4)]);
    assert!(drives.snapshot().is_empty(), "the map is emptied");
    // every slot of the layout exists and is empty: registering at the last place of each pool finds the drive again
    let last_places = [DrivePos { pool: 0, set: 1, drive: 2 }, DrivePos { pool: 1, set: 0, drive: 3 }];
    assert!(last_places.iter().all(|place| drives.at(*place).is_none()), "every slot is empty");
    for place in last_places {
        drives.register(place, &drive.api(), true);
        assert!(drives.at(place).is_some());
    }
}

#[test]
fn register_endpoint_fills_the_map_and_the_place_the_endpoint_names() {
    let drives = LocalDrives::new();
    drives.reset(&[(1, 2)]);
    let d1 = open_drive("ld-regep", 1);
    let ep = d1.api().endpoint();
    drives.register_endpoint(&ep, &d1.api());

    assert!(drives.contains(&ep.string()));
    assert_eq!(drives.at(pos(0, 1)).unwrap().endpoint().string(), ep.string(), "set 0, drive 1");
    assert!(drives.at(pos(0, 0)).is_none(), "the other slot stays empty");
    assert_eq!(drives.via_endpoint(&ep).unwrap().endpoint().string(), ep.string(), "the matrix answers local callers");
}
