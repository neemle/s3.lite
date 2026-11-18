use super::super::*;
use crate::tests::TempDir;

#[test]
fn a_path_is_on_the_same_disk_as_itself_and_its_children() {
    let d = TempDir::new("samedisk");
    d.write("sub/f", "x");
    assert!(same_disk(d.path().to_str().unwrap(), &d.join("sub")).unwrap());
    assert!(same_disk(&d.join("sub/f"), d.path().to_str().unwrap()).unwrap());
    assert!(same_disk("/", "/").unwrap());
}

#[test]
fn pseudo_filesystems_are_other_disks() {
    assert!(!same_disk("/proc", "/").unwrap());
    assert!(!same_disk("/", "/proc").unwrap());
}

#[test]
fn missing_paths_are_errors_on_either_side() {
    let e = same_disk("/", "/definitely/not/here").unwrap_err();
    assert_eq!(e.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::NotFound);
    assert!(same_disk("/definitely/not/here", "/").is_err());
}

#[test]
fn root_disk_check_follows_the_device_of_the_given_root() {
    let d = TempDir::new("rootdisk");
    let temporary = d.path().to_str().unwrap();
    assert!(is_root_disk(temporary, temporary).unwrap());
    assert!(!is_root_disk("/proc", "/").unwrap());
    assert!(is_root_disk("/definitely/not/here", "/").is_err());
}

#[test]
fn file_system_names_come_from_the_statfs_magic_number() {
    let table = fs_type2_string_map();
    assert_eq!(table.len(), 16);
    let expected = [
        (0x1021994i64, "TMPFS"),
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
    for (magic, name) in expected {
        assert_eq!(get_fs_type(magic), name, "magic {magic:#x}");
    }
    assert_eq!(table["ef53"], "EXT4");
}

#[test]
fn unknown_magic_numbers_are_reported_as_unknown() {
    assert_eq!(get_fs_type(0), "UNKNOWN");
    assert_eq!(get_fs_type(0xdeadbeef), "UNKNOWN");
    assert_eq!(get_fs_type(-1), "UNKNOWN", "a negative f_type prints as two's complement hex, which is no known magic");
}
