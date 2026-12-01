use super::*;

fn disk(pool_index: i64, disk_index: i64) -> admin_types::Disk {
    admin_types::Disk { pool_index, disk_index, total_space: 100, available_space: 40, ..Default::default() }
}

#[test]
fn only_the_data_drives_of_the_pools_that_exist_count_for_the_usable_capacity() {
    let mut storage_info = StorageInfo::default();
    storage_info.backend.standard_sc_data = vec![2];
    // a drive of no pool, a drive of a pool nobody knows, two data drives and a parity drive
    let disks = [disk(-1, 0), disk(3, 0), disk(0, 0), disk(0, 1), disk(0, 2)];
    assert_eq!(get_total_usable_capacity(&disks, &storage_info), 200);
    assert_eq!(get_total_usable_capacity_free(&disks, &storage_info), 80);
    assert_eq!(get_total_usable_capacity(&[], &storage_info), 0);
}

#[test]
fn the_raw_capacity_report_includes_parity_as_well_as_data_drives() {
    let disks = [disk(0, 0), disk(0, 1), disk(0, 2)];
    assert_eq!(crate::cmd::get_total_capacity(&disks), 300);
    assert_eq!(crate::cmd::get_total_capacity_free(&disks), 120);
    assert_eq!(crate::cmd::get_total_capacity(&[]), 0);
    assert_eq!(crate::cmd::get_total_capacity_free(&[]), 0);
}
