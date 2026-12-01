use super::{DiskInfo, DiskReporter, admin_types};

#[test]
fn a_partially_used_drive_reports_its_fractional_utilization() {
    const TEBIBYTE: u64 = 1024_u64.pow(4);
    let info = DiskInfo { total: 8 * TEBIBYTE, used: TEBIBYTE, free: 7 * TEBIBYTE, ..Default::default() };
    let mut report = admin_types::Disk::default();
    DiskReporter::copy_usage(&mut report, &info);

    assert_eq!((report.total_space, report.used_space, report.available_space), (info.total, info.used, info.free));
    assert_eq!(report.utilization, 12.5);
}
