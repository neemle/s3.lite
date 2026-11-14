//! /proc/diskstats, sysfs and statfs handling of `GetInfo` (Linux), against fake trees in a temp dir.
use super::super::*;
use crate::tests::TempDir;
use std::path::Path;

fn stats(entries: &[(&str, u32, u32)]) -> Vec<(String, u32, u32)> {
    entries.iter().map(|(n, a, b)| (n.to_string(), *a, *b)).collect()
}

fn queue(dir: &TempDir, dev: &str, nr: &str, rot: &str) {
    dir.write(&format!("block/{dev}/queue/nr_requests"), nr);
    dir.write(&format!("block/{dev}/queue/rotational"), rot);
}

#[test]
fn get_info_describes_the_root_filesystem() {
    let i = GetInfo("/", false).unwrap();
    assert!(i.Total > 0 && i.Free <= i.Total);
    assert_eq!(i.Used, i.Total - i.Free);
    assert_ne!(i.FSType, "");
    assert_eq!(i.Name, "", "the device is only looked up with firstTime");
    assert_eq!(i.Rotational, None);
}

#[test]
fn get_info_first_time_agrees_with_the_plain_call_on_the_numbers() {
    let a = GetInfo("/", true).unwrap();
    let b = GetInfo("/", false).unwrap();
    assert_eq!((a.Major, a.Minor, a.FSType), (b.Major, b.Minor, b.FSType));
    if a.Name.is_empty() {
        assert_eq!((a.NRRequests, a.Rotational), (0, None), "no device found: nothing else is filled in");
    }
}

#[test]
fn get_info_reports_a_missing_path_as_the_os_error() {
    let e = GetInfo("/definitely/not/here", true).unwrap_err();
    assert_eq!(e.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::NotFound);
}

#[test]
fn get_info_rejects_a_path_with_a_nul_byte() {
    let e = GetInfo("/tmp/a\0b", false).unwrap_err();
    assert!(e.downcast_ref::<std::ffi::NulError>().is_some(), "{e}");
}

#[test]
fn get_info_distinguishes_filesystems() {
    let root = GetInfo("/", false).unwrap();
    let proc_fs = GetInfo("/proc", false).unwrap();
    assert_ne!((root.Major, root.Minor), (proc_fs.Major, proc_fs.Minor));
}

fn statfs_of(blocks: u64, bfree: u64, bavail: u64, frsize: u64) -> libc::statfs {
    let mut s: libc::statfs = unsafe { std::mem::zeroed() };
    s.f_blocks = blocks as _;
    s.f_bfree = bfree as _;
    s.f_bavail = bavail as _;
    s.f_frsize = frsize as _;
    s.f_files = 1000;
    s.f_ffree = 400;
    s.f_type = 0xef53;
    s
}

#[test]
fn statfs_counts_become_bytes_without_the_reserved_blocks() {
    let i = infoFromStatfs(&statfs_of(1000, 300, 200, 4096));
    assert_eq!(i.Total, 4096 * 900, "root-reserved blocks (bfree - bavail) are not part of the total");
    assert_eq!(i.Free, 4096 * 200);
    assert_eq!((i.Files, i.Ffree), (1000, 400));
    assert_eq!(i.FSType, "EXT4");
    assert_eq!(i.Used, 0, "Used is derived later, after the overflow check");
}

#[test]
fn statfs_arithmetic_wraps_like_go_instead_of_panicking() {
    // bavail > bfree is nonsense a corrupted filesystem can report: no debug-build overflow panic.
    let i = infoFromStatfs(&statfs_of(100, 5, 10, 4096));
    assert_eq!(i.Free, 4096 * 10);
    assert_eq!(i.Total, 4096 * 105);
    let huge = infoFromStatfs(&statfs_of(u64::MAX / 2, 0, u64::MAX / 2, 4096));
    assert_eq!(huge.Free, 4096u64.wrapping_mul(u64::MAX / 2));
}

#[test]
fn free_space_above_total_is_a_corruption_error() {
    let ok = Info { Total: 10, Free: 10, ..Default::default() };
    checkFreeSpace(&ok, "/x").unwrap();
    let bad = Info { Total: 10, Free: 11, ..Default::default() };
    let e = checkFreeSpace(&bad, "/mnt/d1").unwrap_err();
    assert_eq!(e.to_string(), "detected free space (11) > total drive space (10), fs corruption at (/mnt/d1). please run 'fsck'");
}

#[test]
fn find_device_matches_numbers_and_skips_loop_devices() {
    let t = stats(&[("loop0", 7, 0), ("sda", 8, 0), ("sda1", 8, 1), ("loop7", 8, 1), ("nvme0n1", 259, 0)]);
    assert_eq!(findDevice(&t, 8, 1).as_deref(), Some("sda1"));
    assert_eq!(findDevice(&t, 259, 0).as_deref(), Some("nvme0n1"));
    assert_eq!(findDevice(&t, 7, 0), None, "loop devices are ignored");
    assert_eq!(findDevice(&t, 1, 1), None);
    assert_eq!(findDevice(&[], 8, 0), None);
    let only_loop_for_the_numbers = stats(&[("loop3", 8, 1)]);
    assert_eq!(findDevice(&only_loop_for_the_numbers, 8, 1), None);
}

#[test]
fn proc_diskstats_lists_name_and_numbers_and_skips_short_lines() {
    let d = TempDir::new("diskstats");
    let f = d.write("diskstats", "   8       0 sda 100 0 0 0\n   short line\n\n   8       1 sda1 5 6 7\n 259 0 nvme0n1 1\n");
    let got = procDiskstats(Path::new(&f)).unwrap();
    assert_eq!(got, stats(&[("sda", 8, 0), ("sda1", 8, 1), ("nvme0n1", 259, 0)]));
}

#[test]
fn proc_diskstats_errors_on_missing_file_and_bad_numbers() {
    let d = TempDir::new("diskstats-bad");
    assert!(procDiskstats(&d.path().join("nope")).is_err());
    let bad_major = d.write("a", "x 0 sda\n");
    assert!(procDiskstats(Path::new(&bad_major)).is_err());
    let bad_minor = d.write("b", "8 y sda\n");
    assert!(procDiskstats(Path::new(&bad_minor)).is_err());
    let real = procDiskstats(Path::new("/proc/diskstats"));
    assert!(real.is_ok(), "the kernel table always parses: {real:?}");
}

#[test]
fn queue_stats_read_both_sysfs_files() {
    let d = TempDir::new("queue");
    queue(&d, "sda", "128\n", "1\n");
    assert_eq!(sysBlockDeviceQueueStats(d.path(), "sda").unwrap(), (128, 1));
    assert!(sysBlockDeviceQueueStats(d.path(), "sdb").is_err());
    queue(&d, "sdc", "many\n", "0\n");
    assert!(sysBlockDeviceQueueStats(d.path(), "sdc").is_err(), "non numeric nr_requests");
    d.write("block/sdd/queue/nr_requests", "8\n");
    assert!(sysBlockDeviceQueueStats(d.path(), "sdd").is_err(), "rotational file missing");
}

#[test]
fn partition_falls_back_to_the_parent_device() {
    let d = TempDir::new("parent");
    queue(&d, "nvme0n1", "1023\n", "0\n");
    let link = d.path().join("class/block/nvme0n1p1");
    std::fs::create_dir_all(link.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink("../../devices/pci0000:00/nvme/nvme0/nvme0n1/nvme0n1p1", &link).unwrap();
    assert_eq!(queueStatsWithParentFallback(d.path(), "nvme0n1p1").unwrap(), (1023, 0));
    assert_eq!(queueStatsWithParentFallback(d.path(), "nvme0n1").unwrap(), (1023, 0), "direct hit needs no link");
}

#[test]
fn missing_device_and_missing_parent_keep_the_first_error() {
    let d = TempDir::new("noparent");
    assert!(queueStatsWithParentFallback(d.path(), "sdz").is_err(), "no sysfs entry and no class/block link");
    let link = d.path().join("class/block/sdz1");
    std::fs::create_dir_all(link.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink("../../devices/virtual/sdz/sdz1", &link).unwrap();
    assert!(queueStatsWithParentFallback(d.path(), "sdz1").is_err(), "the parent has no queue directory either");
    let bare = d.path().join("class/block/bare");
    std::os::unix::fs::symlink("x", &bare).unwrap();
    assert!(queueStatsWithParentFallback(d.path(), "bare").is_err(), "a link without a parent directory name");
}

#[test]
fn fill_device_info_sets_name_queue_depth_and_rotational_flag() {
    let d = TempDir::new("fill");
    queue(&d, "sda", "64\n", "1\n");
    let mut i = Info { Major: 8, Minor: 0, ..Default::default() };
    fillDeviceInfo(&mut i, &stats(&[("sda", 8, 0)]), d.path());
    assert_eq!((i.Name.as_str(), i.NRRequests, i.Rotational), ("sda", 64, Some(true)));

    queue(&d, "sdb", "32\n", "0\n");
    let mut ssd = Info { Major: 8, Minor: 16, ..Default::default() };
    fillDeviceInfo(&mut ssd, &stats(&[("sdb", 8, 16)]), d.path());
    assert_eq!((ssd.NRRequests, ssd.Rotational), (32, Some(false)));
}

#[test]
fn fill_device_info_without_sysfs_keeps_only_the_name() {
    let d = TempDir::new("fill-noqueue");
    let mut i = Info { Major: 9, Minor: 9, ..Default::default() };
    fillDeviceInfo(&mut i, &stats(&[("md9", 9, 9)]), d.path());
    assert_eq!((i.Name.as_str(), i.NRRequests, i.Rotational), ("md9", 0, None));
}

#[test]
fn fill_device_info_leaves_unknown_devices_untouched() {
    let d = TempDir::new("fill-unknown");
    queue(&d, "sda", "64\n", "1\n");
    let mut i = Info { Major: 1, Minor: 2, ..Default::default() };
    fillDeviceInfo(&mut i, &stats(&[("sda", 8, 0), ("loop0", 1, 2)]), d.path());
    assert_eq!((i.Name.as_str(), i.NRRequests, i.Rotational), ("", 0, None));
}

#[test]
fn drive_stats_parse_the_eleven_guaranteed_fields() {
    let d = TempDir::new("stat11");
    let f = d.write("stat", "  1 2 3 4 5 6 7 8 9 10 11\n");
    let s = readDriveStats(&f).unwrap();
    assert_eq!((s.ReadIOs, s.ReadMerges, s.ReadSectors, s.ReadTicks), (1, 2, 3, 4));
    assert_eq!((s.WriteIOs, s.WriteMerges, s.WriteSectors, s.WriteTicks), (5, 6, 7, 8));
    assert_eq!((s.CurrentIOs, s.TotalTicks, s.ReqTicks), (9, 10, 11));
    assert_eq!((s.DiscardIOs, s.DiscardMerges, s.DiscardSectors, s.DiscardTicks, s.FlushIOs, s.FlushTicks), (0, 0, 0, 0, 0, 0));
}

#[test]
fn drive_stats_parse_the_discard_fields_when_present() {
    let d = TempDir::new("stat15");
    let f = d.write("stat", "1 2 3 4 5 6 7 8 9 10 11 12 13 14 15\n");
    let s = readDriveStats(&f).unwrap();
    assert_eq!((s.DiscardIOs, s.DiscardMerges, s.DiscardSectors, s.DiscardTicks), (12, 13, 14, 15));
    let partial = d.write("stat14", "1 2 3 4 5 6 7 8 9 10 11 12 13 14\n");
    let p = readDriveStats(&partial).unwrap();
    assert_eq!((p.DiscardIOs, p.DiscardTicks), (0, 0), "14 fields: the discard group is incomplete and ignored");
}

#[test]
fn drive_stats_reject_short_unreadable_and_non_numeric_files() {
    let d = TempDir::new("statbad");
    let short = d.write("short", "1 2 3\n");
    let e = readDriveStats(&short).unwrap_err();
    assert_eq!(e.to_string(), format!("found invalid format while reading {short}"));
    assert!(readDriveStats(&d.join("absent")).is_err());
    let junk = d.write("junk", "1 2 x 4 5 6 7 8 9 10 11\n");
    assert!(readDriveStats(&junk).is_err());
}

#[test]
fn read_stat_reads_only_the_first_line() {
    let d = TempDir::new("readstat");
    let f = d.write("stat", "  7  8\t9 \nignored 1 2\n");
    assert_eq!(readStat(&f).unwrap(), vec![7, 8, 9]);
    assert_eq!(readStat(&d.write("empty", "")).unwrap(), Vec::<u64>::new());
}

#[test]
fn get_drive_stats_reads_the_sysfs_path_of_the_device() {
    let e = GetDriveStats(4_000_000, 4_000_000).unwrap_err();
    assert_eq!(e.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::NotFound);
}

#[test]
fn get_info_fills_the_device_from_the_injected_kernel_tables() {
    let probe = GetInfo("/", false).unwrap();
    let d = TempDir::new("e2e");
    let table = d.write("diskstats", &format!("   7 0 loop0 1 2 3
 {} {} vda1 1 2 3
", probe.Major, probe.Minor));
    queue(&d, "vda1", "256
", "0
");
    let i = getInfoFrom("/", true, Path::new(&table), d.path()).unwrap();
    assert_eq!((i.Name.as_str(), i.NRRequests, i.Rotational), ("vda1", 256, Some(false)));
    assert_eq!((i.Total, i.Major, i.Minor), (probe.Total, probe.Major, probe.Minor));
    let plain = getInfoFrom("/", false, Path::new(&table), d.path()).unwrap();
    assert_eq!((plain.Name.as_str(), plain.NRRequests, plain.Rotational), ("", 0, None), "firstTime=false skips the lookup");
}

#[test]
fn get_info_survives_an_unreadable_disk_table() {
    let d = TempDir::new("e2e-bad");
    let i = getInfoFrom("/", true, &d.path().join("absent"), d.path()).unwrap();
    assert_eq!((i.Name.as_str(), i.Rotational), ("", None));
    assert!(i.Total > 0);
}

#[test]
fn directories_are_not_readable_as_tables() {
    let d = TempDir::new("as-dir");
    let e = procDiskstats(d.path()).unwrap_err();
    assert_eq!(e.downcast_ref::<std::io::Error>().unwrap().raw_os_error(), Some(libc::EISDIR));
    let e = readStat(d.path().to_str().unwrap()).unwrap_err();
    assert_eq!(e.downcast_ref::<std::io::Error>().unwrap().raw_os_error(), Some(libc::EISDIR));
}

#[test]
fn rotational_file_must_be_numeric_too() {
    let d = TempDir::new("rot");
    queue(&d, "sde", "8
", "maybe
");
    assert!(sysBlockDeviceQueueStats(d.path(), "sde").is_err());
}
