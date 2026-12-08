use super::*;
use crate::tests::TempDir;

const MOUNTS: &str = "\
proc /proc proc rw,nosuid,nodev,noexec,relatime 0 0
/dev/sda1 / ext4 rw,relatime,errors=remount-ro 0 1
/dev/sdb1 /mnt/data xfs rw,noatime 0 0
/dev/sdc1 /mnt/data/sub ext4 ro 5 7
";

fn table(text: &str) -> MountTable {
    MountTable::parse(text).unwrap()
}

#[test]
fn every_well_formed_line_contributes_its_mount_point() {
    assert_eq!(table(MOUNTS).mount_points, ["/proc", "/", "/mnt/data", "/mnt/data/sub"]);
    assert!(table("").mount_points.is_empty());
}

#[test]
fn lines_with_another_field_count_are_ignored() {
    let text = "short line\ndev /a ext4 rw 0 0 extra\ndev /b ext4 rw 0 0\n\n";
    assert_eq!(table(text).mount_points, ["/b"]);
}

#[test]
fn a_last_line_without_a_newline_still_counts() {
    assert_eq!(table("dev /a ext4 rw 0 0").mount_points, ["/a"]);
}

#[test]
fn a_non_numeric_dump_frequency_or_pass_number_is_a_parse_error() {
    assert!(MountTable::parse("dev /a ext4 rw x 0\n").is_err());
    assert!(MountTable::parse("dev /a ext4 rw 0 y\n").is_err());
}

#[test]
fn relative_paths_are_refused() {
    let error = table(MOUNTS).check_cross_mounts("mnt/data").unwrap_err();
    assert_eq!(error.to_string(), "Invalid argument, path (mnt/data) is expected to be absolute");
}

#[test]
fn a_path_with_no_submounts_passes() {
    let mounts = table(MOUNTS);
    mounts.check_cross_mounts("/mnt/data/sub").unwrap();
    mounts.check_cross_mounts("/srv/other").unwrap();
    table("").check_cross_mounts("/anything").unwrap();
}

#[test]
fn a_path_that_is_itself_a_mount_point_passes() {
    table("d /mnt/data xfs rw 0 0\n").check_cross_mounts("/mnt/data").unwrap();
    table("d /mnt/data/ xfs rw 0 0\n").check_cross_mounts("/mnt/data/").unwrap();
}

#[test]
fn submounts_are_reported_with_every_location() {
    let error = table(MOUNTS).check_cross_mounts("/mnt/data").unwrap_err();
    assert_eq!(
        error.to_string(),
        "Cross-device mounts detected on path (/mnt/data) at following locations [/mnt/data/sub]. Export path should not have any sub-mounts, refusing to start."
    );
    let two = table("a /m/x ext4 rw 0 0\nb /m/y ext4 rw 0 0\n").check_cross_mounts("/m").unwrap_err();
    assert!(two.to_string().contains("[/m/x /m/y]"), "{two}");
    assert!(table(MOUNTS).check_cross_mounts("/").is_err(), "everything is below the root");
}

#[test]
fn the_mount_point_itself_is_compared_literally_like_in_reference() {
    // Go: `if mount.Path != path`, so a trailing slash on the export path makes its own mount look foreign.
    let error = table(MOUNTS).check_cross_mounts("/mnt/data/sub/").unwrap_err();
    assert!(error.to_string().contains("[/mnt/data/sub]"), "{error}");
}

#[test]
fn a_shared_name_prefix_is_not_a_submount() {
    let mounts = table("d /tmp/fsmount ext4 rw 0 0\n");
    mounts.check_cross_mounts("/tmp/fs").unwrap();
    mounts.check_cross_mounts("/tmp/fsmount/deeper").unwrap();
}

#[test]
fn every_path_is_checked_against_the_given_file() {
    let directory = TempDir::new("cross");
    let file = directory.write("mounts", MOUNTS);
    check_against(&["/srv/a".to_string(), "/mnt/data/sub".to_string()], &file).unwrap();
    check_against(&[], &file).unwrap();
    let error = check_against(&["/srv/a".to_string(), "/mnt/data".to_string()], &file).unwrap_err();
    assert!(error.to_string().contains("(/mnt/data)"), "{error}");
    assert!(check_against(&["rel".to_string()], &file).is_err());
    assert!(check_against(&["/srv/a".to_string()], &directory.join("absent")).is_err());
    let broken = directory.write("broken", "dev /a ext4 rw x 0\n");
    assert!(check_against(&["/srv/a".to_string()], &broken).is_err());
}

#[test]
fn the_kernel_mount_table_is_read_and_parsed() {
    check_cross_device(&["/definitely/not/a/mount/point".to_string()]).unwrap();
    check_cross_device(&[]).unwrap();
    assert!(check_cross_device(&["relative".to_string()]).is_err());
}
