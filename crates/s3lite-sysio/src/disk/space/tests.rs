use super::*;
use crate::tests::TempDir;

fn statfs_of(blocks: u64, bfree: u64, bavail: u64, frsize: i64) -> libc::statfs {
    // SAFETY: `statfs` is plain old data, an all-zero value is valid.
    let mut stats: libc::statfs = unsafe { std::mem::zeroed() };
    stats.f_blocks = blocks;
    stats.f_bfree = bfree;
    stats.f_bavail = bavail;
    stats.f_frsize = frsize;
    stats
}

#[test]
fn statfs_counts_become_bytes_without_the_reserved_blocks() {
    let mut stats = statfs_of(1000, 300, 200, 4096);
    stats.f_files = 50;
    stats.f_ffree = 20;
    stats.f_type = 0xef53;
    let info = Info::from_statfs(&stats, libc::makedev(8, 17), "/data").unwrap();
    // total = frsize * (blocks - (bfree - bavail)), free = frsize * bavail
    assert_eq!((info.total, info.free, info.used), (4096 * 900, 4096 * 200, 4096 * 700));
    assert_eq!((info.files, info.ffree), (50, 20));
    assert_eq!((info.fs_type.as_str(), info.major, info.minor), ("EXT4", 8, 17));
}

#[test]
fn free_space_above_total_is_a_corruption_error() {
    let error = Info::from_statfs(&statfs_of(10, 20, 20, 4096), 0, "/mnt/bad").unwrap_err().to_string();
    assert!(error.contains("detected free space (81920) > total drive space (40960)"), "{error}");
    assert!(error.contains("/mnt/bad") && error.contains("fsck"), "{error}");
}

#[test]
fn statfs_arithmetic_wraps_like_the_reference_instead_of_trapping() {
    // bfree < bavail: the reserved block count wraps to 2^64 - 2, so blocks - reserved wraps back to 12
    let info = Info::from_statfs(&statfs_of(10, 3, 5, 4096), 0, "/").unwrap();
    assert_eq!((info.total, info.free), (4096 * 12, 4096 * 5));
}

#[test]
fn a_full_volume_has_nothing_free_and_all_used() {
    let info = Info::from_statfs(&statfs_of(100, 0, 0, 512), 0, "/").unwrap();
    assert_eq!((info.total, info.free, info.used), (51200, 0, 51200));
}

#[test]
fn file_system_names_come_from_the_statfs_magic_number() {
    let table: [(i64, &str); 16] = [
        (0x1021994, "TMPFS"),
        (0x137d, "EXT"),
        (0x4244, "HFS"),
        (0x4d44, "MSDOS"),
        (0x52654973, "REISERFS"),
        (0x5346544e, "NTFS"),
        (0x58465342, "XFS"),
        (0x61756673, "AUFS"),
        (0x6969, "NFS"),
        (0xef51, "EXT2OLD"),
        (0xef53, "EXT4"),
        (0xf15f, "ecryptfs"),
        (0x794c7630, "overlayfs"),
        (0x2fc12fc1, "zfs"),
        (0xff534d42, "cifs"),
        (0x53464846, "wslfs"),
    ];
    for (magic, name) in table {
        assert_eq!(fs_type_name(magic), name, "{magic:#x}");
    }
    assert_eq!(fs_type_name(0), "UNKNOWN");
    assert_eq!(fs_type_name(-1), "UNKNOWN");
}

#[test]
fn get_info_describes_the_volume_of_a_directory() {
    let directory = TempDir::new("get-info");
    let info = get_info(directory.path().to_str().unwrap()).unwrap();
    assert!(info.total > 0 && info.free <= info.total);
    assert_eq!(info.used, info.total - info.free);
    assert!(!info.fs_type.is_empty());
    let metadata = std::fs::metadata(directory.path()).unwrap();
    assert_eq!((libc::major(metadata.dev()), libc::minor(metadata.dev())), (info.major, info.minor));
}

#[test]
fn a_symlinked_drive_path_reports_the_volume_it_points_to() {
    let directory = TempDir::new("drive-symlink");
    let volume = directory.join("volume");
    let alias = directory.join("drive");
    std::fs::create_dir(&volume).unwrap();
    std::os::unix::fs::symlink(&volume, &alias).unwrap();

    let mounted = get_info(&volume).unwrap();
    let linked = get_info(&alias).unwrap();
    assert_eq!((linked.major, linked.minor), (mounted.major, mounted.minor));
    assert_eq!(linked.fs_type, mounted.fs_type);
    assert_eq!(linked.total, mounted.total);
    assert!(is_root_disk(&alias, &volume).unwrap());
}

#[test]
fn get_info_reports_a_missing_path_and_a_path_with_a_nul_byte_as_io_errors() {
    let missing = get_info("/no/such/dir").unwrap_err();
    assert_eq!(missing.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::NotFound);
    let nul = get_info("/tmp/a\0b").unwrap_err();
    assert_eq!(nul.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::InvalidInput);
}

#[test]
fn get_info_rejects_a_nul_path_before_calling_the_kernel() {
    let error = get_info("/synthetic\0path").unwrap_err();
    assert_eq!(error.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::InvalidInput);
}

#[test]
fn pseudo_file_systems_are_other_disks_than_the_root() {
    let directory = TempDir::new("root-disk");
    let path = directory.path().to_str().unwrap();
    assert!(is_root_disk(path, path).unwrap(), "a path is on the disk of itself");
    assert!(!is_root_disk("/proc", "/").unwrap());
}

#[test]
fn a_missing_path_is_an_error_on_either_side_of_the_root_disk_test() {
    assert!(is_root_disk("/no/such/dir", "/").is_err());
    assert!(is_root_disk("/", "/no/such/dir").is_err());
}

#[test]
fn info_is_cloneable_printable_and_empty_by_default() {
    let info = Info { total: 7, fs_type: "XFS".to_string(), ..Info::default() };
    let copy = info.clone();
    assert_eq!((copy.total, copy.free, copy.fs_type.as_str()), (7, 0, "XFS"));
    assert!(format!("{info:?}").contains("XFS"));
}
