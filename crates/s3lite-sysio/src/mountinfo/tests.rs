use super::*;
use crate::prelude::Result;
use crate::tests::TempDir;

const MOUNTS: &str = "\
proc /proc proc rw,nosuid,nodev,noexec,relatime 0 0
/dev/sda1 / ext4 rw,relatime,errors=remount-ro 0 1
/dev/sdb1 /mnt/data xfs rw,noatime 0 0
/dev/sdc1 /mnt/data/sub ext4 ro 5 7
";

fn parse(text: &str) -> Result<MountInfos> {
    parse_mount_from(&mut text.as_bytes())
}

fn paths(mounts: &MountInfos) -> Vec<&str> {
    mounts.0.iter().map(|x| x.path.as_str()).collect()
}

// ----------------------------------------------------------------------------------------------- types

#[test]
fn mount_info_prints_its_path() {
    let mount = MountInfo { path: "/data".into() };
    assert_eq!(mount.string(), "/data");
    assert_eq!(mount.to_string(), "/data");
    assert_eq!(format!("{}", mount), "/data");
    assert_eq!(MountInfo::default().path, "");
    assert!(MountInfos::default().0.is_empty());
    let all = MountInfos(vec![mount.clone(), mount]);
    assert_eq!(all.0.len(), 2);
    assert!(format!("{:?}", all).starts_with("MountInfos([MountInfo {"));
}

// ----------------------------------------------------------------------------------------------- parseMountFrom

#[test]
fn parses_every_well_formed_line() {
    let mounts = parse(MOUNTS).unwrap();
    assert_eq!(paths(&mounts), ["/proc", "/", "/mnt/data", "/mnt/data/sub"]);
}

#[test]
fn lines_with_the_wrong_field_count_are_ignored() {
    let mounts = parse("a /a ext4 rw 0\nb /b ext4 rw 0 0 extra\n\nc /c ext4 rw 0 0\n").unwrap();
    assert_eq!(paths(&mounts), ["/c"]);
}

#[test]
fn a_last_line_without_a_newline_is_not_a_complete_record() {
    let mounts = parse("a /a ext4 rw 0 0\nb /b ext4 rw 0 0").unwrap();
    assert_eq!(paths(&mounts), ["/a"], "the Go scanner loop stops at a line that does not end in a newline");
}

#[test]
fn empty_input_has_no_mounts() {
    assert!(parse("").unwrap().0.is_empty());
}

#[test]
fn non_numeric_freq_or_pass_is_a_parse_error() {
    let freq = parse("a /a ext4 rw x 0\n").unwrap_err();
    assert!(freq.downcast_ref::<std::num::ParseIntError>().is_some(), "{freq}");
    let pass = parse("a /a ext4 rw 0 y\n").unwrap_err();
    assert!(pass.downcast_ref::<std::num::ParseIntError>().is_some(), "{pass}");
    assert!(parse("a /a ext4 rw -1 -2\n").is_ok(), "signed integers are what Go's Atoi accepts");
}

#[test]
fn read_errors_of_the_source_are_returned() {
    struct Broken;
    impl std::io::Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("disk gone"))
        }
    }
    let error = parse_mount_from(&mut Broken).unwrap_err();
    assert_eq!(error.to_string(), "disk gone");
}

// ----------------------------------------------------------------------------------------------- readProcMounts

#[test]
fn read_proc_mounts_reads_the_given_file() {
    let directory = TempDir::new("mounts");
    let f = directory.write("mounts", MOUNTS);
    assert_eq!(read_proc_mounts(&f).unwrap().0.len(), 4);
    assert_eq!(read_proc_mounts(&directory.join("absent")).unwrap_err().downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::NotFound);
}

#[test]
fn the_kernel_mount_table_parses() {
    let mounts = read_proc_mounts(PROC_MOUNTS_PATH).unwrap();
    assert!(!mounts.0.is_empty());
    assert!(mounts.0.iter().any(|x| x.path == "/proc"), "/proc is a proc mount in every Linux container");
    assert_eq!(EXPECTED_NUM_FIELDS_PER_LINE, 6);
}

// ----------------------------------------------------------------------------------------------- cross device checks

#[test]
fn relative_paths_are_refused() {
    let mounts = parse(MOUNTS).unwrap();
    let error = mounts.check_cross_mounts("mnt/data").unwrap_err();
    assert_eq!(error.to_string(), "Invalid argument, path (mnt/data) is expected to be absolute");
}

#[test]
fn a_path_with_no_submounts_passes() {
    let mounts = parse(MOUNTS).unwrap();
    mounts.check_cross_mounts("/mnt/data/sub").unwrap();
    mounts.check_cross_mounts("/srv/other").unwrap();
    parse("").unwrap().check_cross_mounts("/anything").unwrap();
}

#[test]
fn a_path_that_is_itself_a_mount_point_passes() {
    parse("d /mnt/data xfs rw 0 0\n").unwrap().check_cross_mounts("/mnt/data").unwrap();
    parse("d /mnt/data/ xfs rw 0 0\n").unwrap().check_cross_mounts("/mnt/data/").unwrap();
}

#[test]
fn submounts_are_reported_with_every_location() {
    let mounts = parse(MOUNTS).unwrap();
    let error = mounts.check_cross_mounts("/mnt/data").unwrap_err();
    assert_eq!(
        error.to_string(),
        "Cross-device mounts detected on path (/mnt/data) at following locations [/mnt/data/sub]. Export path should not have any sub-mounts, refusing to start."
    );
    let two = parse("a /m/x ext4 rw 0 0\nb /m/y ext4 rw 0 0\n").unwrap().check_cross_mounts("/m").unwrap_err();
    assert!(two.to_string().contains("[/m/x /m/y]"), "{two}");
    assert!(parse(MOUNTS).unwrap().check_cross_mounts("/").is_err(), "everything is below the root");
}

#[test]
fn the_mount_point_itself_is_compared_literally_like_in_go() {
    // Go: `if mount.Path != path`, so a trailing slash on the export path makes its own mount look foreign.
    let mounts = parse(MOUNTS).unwrap();
    let error = mounts.check_cross_mounts("/mnt/data/sub/").unwrap_err();
    assert!(error.to_string().contains("[/mnt/data/sub]"), "{error}");
}

#[test]
fn a_shared_name_prefix_is_not_a_submount() {
    let mounts = parse("d /tmp/fsmount ext4 rw 0 0\n").unwrap();
    mounts.check_cross_mounts("/tmp/fs").expect("/tmp/fsmount is not below /tmp/fs");
    mounts.check_cross_mounts("/tmp/fsmount/deeper").unwrap();
}

#[test]
fn check_cross_device_checks_every_path_against_the_given_file() {
    let directory = TempDir::new("cross");
    let f = directory.write("mounts", MOUNTS);
    check_cross_device_in_mounts(&["/srv/a".to_string(), "/mnt/data/sub".to_string()], &f).unwrap();
    check_cross_device_in_mounts(&[], &f).unwrap();
    let error = check_cross_device_in_mounts(&["/srv/a".to_string(), "/mnt/data".to_string()], &f).unwrap_err();
    assert!(error.to_string().contains("(/mnt/data)"), "{error}");
    assert!(check_cross_device_in_mounts(&["rel".to_string()], &f).is_err());
    assert!(check_cross_device_in_mounts(&["/srv/a".to_string()], &directory.join("absent")).is_err());
}

#[test]
fn check_cross_device_reads_the_real_mount_table() {
    check_cross_device(&["/definitely/not/a/mount/point".to_string()]).unwrap();
    check_cross_device(&[]).unwrap();
    assert!(check_cross_device(&["relative".to_string()]).is_err());
}

// ----------------------------------------------------------------------------------------------- IsLikelyMountPoint

#[test]
fn missing_paths_are_not_mount_points() {
    assert!(!is_likely_mount_point("/definitely/not/here"));
    let directory = TempDir::new("mp-missing");
    assert!(!is_likely_mount_point(&directory.join("no/such/child")), "the parent exists but the path does not");
}

#[test]
fn a_plain_directory_is_not_a_mount_point() {
    let directory = TempDir::new("mp-plain");
    directory.write("sub/f", "x");
    assert!(!is_likely_mount_point(&directory.join("sub")));
    assert!(!is_likely_mount_point(&format!("{}/", directory.join("sub"))), "a trailing slash does not change the answer");
    assert!(!is_likely_mount_point(&directory.join("sub/f")), "a file on the same device as its directory");
}

#[test]
fn a_symlink_is_never_a_mount_point() {
    let directory = TempDir::new("mp-link");
    std::os::unix::fs::symlink("/proc", directory.path().join("link")).unwrap();
    assert!(!is_likely_mount_point(&directory.join("link")));
}

#[test]
fn a_directory_on_another_device_than_its_parent_is_a_mount_point() {
    assert!(is_likely_mount_point("/proc"), "procfs is mounted below /");
}

#[test]
fn paths_without_a_parent_component_resolve_against_the_working_directory() {
    assert!(is_likely_mount_point("."), "'.' and its (empty) parent are the same inode, which the bind-mount rule reports");
    assert!(is_likely_mount_point("//"), "the root is its own parent");
}

#[test]
fn the_filesystem_root_has_no_parent_to_compare_with() {
    // "/" trims to "" whose parent lookup fails; the port answers false (Go would compare with the working directory).
    assert!(!is_likely_mount_point("/"));
}
