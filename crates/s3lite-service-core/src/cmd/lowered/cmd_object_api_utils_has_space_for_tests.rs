use super::*;
use crate::cmd::AppState;
use std::sync::atomic::Ordering;

fn disk(total: u64, used: u64) -> DiskInfo {
    DiskInfo {
        total,
        free: total - used,
        used,
        free_inodes: 2_000,
        used_inodes: 1_000,
        ..Default::default()
    }
}

#[test]
fn pool_capacity_reserves_space_and_accounts_for_erasure_overhead() {
    let app = AppState::new();
    let drives = [Some(disk(10_000, 9_000))];
    assert!(has_space_for(app.host_ports(), &drives, 200).unwrap());
    assert!(!has_space_for(app.host_ports(), &drives, 470).unwrap());
    assert!(!has_space_for(app.host_ports(), &drives, 500).unwrap());

    let drives = [Some(disk(2 << 30, 0))];
    assert!(has_space_for(app.host_ports(), &drives, -1).unwrap());
}

#[test]
fn inode_exhaustion_blocks_erasure_writes_when_the_filesystem_counts_inodes() {
    let app = AppState::new();
    let mut nearly_full = disk(10_000, 500);
    nearly_full.free_inodes = DISK_MIN_INODES as u64 - 1;
    let drives = [Some(nearly_full.clone())];
    assert!(!has_space_for(app.host_ports(), &drives, 100).unwrap());

    app.cells.rt.is_erasure_sd.store(true, Ordering::Relaxed);
    assert!(has_space_for(app.host_ports(), &drives, 100).unwrap());

    app.cells.rt.is_erasure_sd.store(false, Ordering::Relaxed);
    nearly_full.used_inodes = 0;
    nearly_full.free_inodes = 0;
    assert!(has_space_for(app.host_ports(), &[Some(nearly_full)], 100).unwrap());
}

#[test]
fn capacity_is_unknown_when_too_few_drives_report_a_size() {
    let app = AppState::new();
    let failed = DiskInfo { endpoint: "/drives/c".into(), error: "disk not found".into(), ..Default::default() };
    let drives = [Some(disk(10_000, 0)), None, Some(failed), Some(DiskInfo::default())];

    let error = has_space_for(app.host_ports(), &drives, 200).unwrap_err();
    assert!(error.to_string().ends_with("found 1"));
    assert!(has_space_for(app.host_ports(), &[], 200).unwrap_err().to_string().ends_with("found 0"));
}
