use super::*;
use crate::prelude::Result;
use crate::tests::TempDir;

const MOUNTS: &str = "\
proc /proc proc rw,nosuid,nodev,noexec,relatime 0 0
/dev/sda1 / ext4 rw,relatime,errors=remount-ro 0 1
/dev/sdb1 /mnt/data xfs rw,noatime 0 0
/dev/sdc1 /mnt/data/sub ext4 ro 5 7
";

fn parse(text: &str) -> Result<mountInfos> {
    parseMountFrom(&mut text.as_bytes())
}

fn paths(m: &mountInfos) -> Vec<&str> {
    m.0.iter().map(|x| x.Path.as_str()).collect()
}

// ----------------------------------------------------------------------------------------------- types

#[test]
fn mount_info_prints_its_path() {
    let m = mountInfo { Device: "/dev/sda1".into(), Path: "/data".into(), ..Default::default() };
    assert_eq!(m.String(), "/data");
    assert_eq!(m.to_string(), "/data");
    assert_eq!(format!("{}", m.clone()), "/data");
    assert!(format!("{:?}", m).contains("Device: \"/dev/sda1\""));
    assert_eq!(mountInfo::default().Path, "");
    assert!(mountInfos::default().0.is_empty());
    let all = mountInfos(vec![m.clone(), m]);
    assert_eq!(all.clone().0.len(), 2);
    assert!(format!("{:?}", all).starts_with("mountInfos([mountInfo {"));
}

// ----------------------------------------------------------------------------------------------- parseMountFrom

#[test]
fn parses_every_well_formed_line_into_its_six_fields() {
    let m = parse(MOUNTS).unwrap();
    assert_eq!(paths(&m), ["/proc", "/", "/mnt/data", "/mnt/data/sub"]);
    let last = &m.0[3];
    assert_eq!(last.Device, "/dev/sdc1");
    assert_eq!(last.FSType, "ext4");
    assert_eq!(last.Options, vec!["ro".to_string()]);
    assert_eq!((last.Freq.as_str(), last.Pass.as_str()), ("5", "7"));
    assert_eq!(m.0[1].Options, vec!["rw", "relatime", "errors=remount-ro"]);
    assert_eq!(m.0[0].FSType, "proc");
}

#[test]
fn lines_with_the_wrong_field_count_are_ignored() {
    let m = parse("a /a ext4 rw 0\nb /b ext4 rw 0 0 extra\n\nc /c ext4 rw 0 0\n").unwrap();
    assert_eq!(paths(&m), ["/c"]);
}

#[test]
fn a_last_line_without_a_newline_is_not_a_complete_record() {
    let m = parse("a /a ext4 rw 0 0\nb /b ext4 rw 0 0").unwrap();
    assert_eq!(paths(&m), ["/a"], "the Go scanner loop stops at a line that does not end in a newline");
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
    let e = parseMountFrom(&mut Broken).unwrap_err();
    assert_eq!(e.to_string(), "disk gone");
}

// ----------------------------------------------------------------------------------------------- readProcMounts

#[test]
fn read_proc_mounts_reads_the_given_file() {
    let d = TempDir::new("mounts");
    let f = d.write("mounts", MOUNTS);
    assert_eq!(readProcMounts(&f).unwrap().0.len(), 4);
    assert_eq!(readProcMounts(&d.join("absent")).unwrap_err().downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::NotFound);
}

#[test]
fn the_kernel_mount_table_parses() {
    let m = readProcMounts(procMountsPath).unwrap();
    assert!(!m.0.is_empty());
    assert!(m.0.iter().any(|x| x.Path == "/proc" && x.FSType == "proc"), "/proc is a proc mount in every Linux container");
    assert_eq!(expectedNumFieldsPerLine, 6);
}

// ----------------------------------------------------------------------------------------------- cross device checks

#[test]
fn relative_paths_are_refused() {
    let m = parse(MOUNTS).unwrap();
    let e = m.checkCrossMounts("mnt/data").unwrap_err();
    assert_eq!(e.to_string(), "Invalid argument, path (mnt/data) is expected to be absolute");
}

#[test]
fn a_path_with_no_submounts_passes() {
    let m = parse(MOUNTS).unwrap();
    m.checkCrossMounts("/mnt/data/sub").unwrap();
    m.checkCrossMounts("/srv/other").unwrap();
    parse("").unwrap().checkCrossMounts("/anything").unwrap();
}

#[test]
fn a_path_that_is_itself_a_mount_point_passes() {
    parse("d /mnt/data xfs rw 0 0\n").unwrap().checkCrossMounts("/mnt/data").unwrap();
    parse("d /mnt/data/ xfs rw 0 0\n").unwrap().checkCrossMounts("/mnt/data/").unwrap();
}

#[test]
fn submounts_are_reported_with_every_location() {
    let m = parse(MOUNTS).unwrap();
    let e = m.checkCrossMounts("/mnt/data").unwrap_err();
    assert_eq!(
        e.to_string(),
        "Cross-device mounts detected on path (/mnt/data) at following locations [/mnt/data/sub]. Export path should not have any sub-mounts, refusing to start."
    );
    let two = parse("a /m/x ext4 rw 0 0\nb /m/y ext4 rw 0 0\n").unwrap().checkCrossMounts("/m").unwrap_err();
    assert!(two.to_string().contains("[/m/x /m/y]"), "{two}");
    assert!(parse(MOUNTS).unwrap().checkCrossMounts("/").is_err(), "everything is below the root");
}

#[test]
fn the_mount_point_itself_is_compared_literally_like_in_go() {
    // Go: `if mount.Path != path`, so a trailing slash on the export path makes its own mount look foreign.
    let m = parse(MOUNTS).unwrap();
    let e = m.checkCrossMounts("/mnt/data/sub/").unwrap_err();
    assert!(e.to_string().contains("[/mnt/data/sub]"), "{e}");
}

#[test]
fn a_shared_name_prefix_is_not_a_submount() {
    let m = parse("d /tmp/fsmount ext4 rw 0 0\n").unwrap();
    m.checkCrossMounts("/tmp/fs").expect("/tmp/fsmount is not below /tmp/fs");
    m.checkCrossMounts("/tmp/fsmount/deeper").unwrap();
}

#[test]
fn check_cross_device_checks_every_path_against_the_given_file() {
    let d = TempDir::new("cross");
    let f = d.write("mounts", MOUNTS);
    checkCrossDevice(&["/srv/a".to_string(), "/mnt/data/sub".to_string()], &f).unwrap();
    checkCrossDevice(&[], &f).unwrap();
    let e = checkCrossDevice(&["/srv/a".to_string(), "/mnt/data".to_string()], &f).unwrap_err();
    assert!(e.to_string().contains("(/mnt/data)"), "{e}");
    assert!(checkCrossDevice(&["rel".to_string()], &f).is_err());
    assert!(checkCrossDevice(&["/srv/a".to_string()], &d.join("absent")).is_err());
}

#[test]
fn check_cross_device_reads_the_real_mount_table() {
    CheckCrossDevice(&["/definitely/not/a/mount/point".to_string()]).unwrap();
    CheckCrossDevice(&[]).unwrap();
    assert!(CheckCrossDevice(&["relative".to_string()]).is_err());
}

// ----------------------------------------------------------------------------------------------- IsLikelyMountPoint

#[test]
fn missing_paths_are_not_mount_points() {
    assert!(!IsLikelyMountPoint("/definitely/not/here"));
    let d = TempDir::new("mp-missing");
    assert!(!IsLikelyMountPoint(&d.join("no/such/child")), "the parent exists but the path does not");
}

#[test]
fn a_plain_directory_is_not_a_mount_point() {
    let d = TempDir::new("mp-plain");
    d.write("sub/f", "x");
    assert!(!IsLikelyMountPoint(&d.join("sub")));
    assert!(!IsLikelyMountPoint(&format!("{}/", d.join("sub"))), "a trailing slash does not change the answer");
    assert!(!IsLikelyMountPoint(&d.join("sub/f")), "a file on the same device as its directory");
}

#[test]
fn a_symlink_is_never_a_mount_point() {
    let d = TempDir::new("mp-link");
    std::os::unix::fs::symlink("/proc", d.path().join("link")).unwrap();
    assert!(!IsLikelyMountPoint(&d.join("link")));
}

#[test]
fn a_directory_on_another_device_than_its_parent_is_a_mount_point() {
    assert!(IsLikelyMountPoint("/proc"), "procfs is mounted below /");
}

#[test]
fn paths_without_a_parent_component_resolve_against_the_working_directory() {
    assert!(IsLikelyMountPoint("."), "'.' and its (empty) parent are the same inode, which the bind-mount rule reports");
    assert!(IsLikelyMountPoint("//"), "the root is its own parent");
}

#[test]
fn the_filesystem_root_has_no_parent_to_compare_with() {
    // "/" trims to "" whose parent lookup fails; the port answers false (Go would compare with the working directory).
    assert!(!IsLikelyMountPoint("/"));
}
