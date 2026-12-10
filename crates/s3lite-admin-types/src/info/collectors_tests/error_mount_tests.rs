use super::*;

#[test]
fn updatedb_is_reported_as_a_system_error() {
    let fx = Fixture::new("sysupdatedb");
    fx.write("/proc/cmdline", "quiet");
    fx.write("/usr/bin/updatedb", "#!/bin/sh");
    let directory = fx.root.join("usr/bin");
    assert!(in_dirs(&format!("/nonexistent:{}", directory.display()), "updatedb"));
    assert!(!in_dirs("/nonexistent", "updatedb") && !in_dirs("", "updatedb"));
    assert!(sys_errors("n", &format!("/nonexistent:{}", directory.display())).errors.contains(&SYS_ERR_UPDATEDB_INSTALLED.to_string()));
    assert!(!sys_errors("n", "/nonexistent").errors.contains(&SYS_ERR_UPDATEDB_INSTALLED.to_string()));
}

#[test]
fn mount_table_lines_are_parsed_like_the_reference_collector() {
    let line = "36 35 98:0 /mnt1 /mnt/with\\040space rw,noatime master:1 - ext4 /dev/sda1 rw,errors=remount-ro";
    let mount = parse_mountinfo(line).unwrap();
    assert_eq!((mount.device.as_str(), mount.mountpoint.as_str(), mount.fstype.as_str()), ("/dev/sda1", "/mnt/with space", "ext4"));
    assert_eq!(mount.opts, vec!["rw", "noatime", "bind"]);
    let root = parse_mountinfo("1 0 8:1 / / rw - xfs /dev/vda1 rw").unwrap();
    assert_eq!(root.opts, vec!["rw"]);
    assert!(parse_mountinfo("no separator here").is_none());
    assert!(parse_mountinfo("1 0 8:1 - xfs").is_none());
    assert!(parse_mountinfo("1 0 8:1 / / rw - xfs").is_none());
    assert_eq!(unescape_fstab("a\\040b\\011c\\012d\\134e"), "a b\tc\nd\\e");
    assert_eq!(fs_type_name(0xef53), "ext2/ext3");
    assert_eq!(fs_type_name(-12345), "");
}

#[test]
fn partitions_combine_mounts_usage_and_drive_data() {
    let fx = Fixture::new("partitions");
    let mounts = format!(
        "1 0 8:1 / / rw - ext4 /dev/sda1 rw\n2 1 0:5 / /missing/dir rw - ext4 /dev/sdb1 rw\n3 1 0:6 / /proc rw - proc none rw\n4 1 7:0 / {} rw - ext4 /dev/loop0 rw\n5 1 0:7 / /sys rw - sysfs sysfs rw\n6 1 0:8 / {} rw - ext4 scratch rw\n",
        std::env::temp_dir().display(),
        std::env::temp_dir().display()
    );
    fx.write("/proc/1/mountinfo", &mounts).write("/proc/filesystems", "nodev\tsysfs\nnodev\tproc\n\text4\n");
    fx.write("/sys/class/block/sda1/dev", "8:1\n").write("/run/udev/data/b8:1", "S:disk/by-id/x\nE:ID_MODEL=Fixture SSD\nE:ID_REVISION=1.0\nE:ID_OTHER=zzz\n");
    let partitions = block_on(get_partitions(&(), "n:9000"));
    assert!(partitions.node_common.error.is_empty(), "{}", partitions.node_common.error);
    let by_dev: HashMap<&str, &Partition> = partitions.partitions.iter().map(|x| (x.device.as_str(), x)).collect();
    assert_eq!(by_dev.len(), 4, "{:?}", partitions.partitions);
    let root = by_dev["/dev/sda1"];
    assert_eq!((root.major, root.minor, root.model.as_str(), root.revision.as_str()), (8, 1, "Fixture SSD", "1.0"));
    assert_eq!((root.mountpoint.as_str(), root.fs_type.as_str()), ("/", "ext4"));
    assert!(root.space_total > 0 && root.space_free <= root.space_total && root.inode_total > 0 && root.error.is_empty());
    assert!(by_dev["/dev/sdb1"].error.contains("no such file or directory"), "{}", by_dev["/dev/sdb1"].error);
    assert_eq!(by_dev["/dev/loop0"].model, "");
    assert_eq!(by_dev["scratch"].model, "", "a device that is not under /dev has no drive data");
}

#[test]
fn partitions_fall_back_to_the_own_mount_table() {
    let fx = Fixture::new("partitions-self");
    fx.write("/proc/filesystems", "nodev\tsysfs\nnodev\tproc\n\text4\n");
    fx.write("/proc/self/mountinfo", "1 0 8:1 / / rw - ext4 /dev/sda1 rw\n");
    assert_eq!(block_on(get_partitions(&(), "n")).partitions.len(), 1);
    fx.remove("/proc/filesystems");
    assert!(block_on(get_partitions(&(), "n")).node_common.error.contains("/proc/filesystems"), "the mounts are read, the file systems are not");
    fx.remove("/proc/self/mountinfo");
    assert!(!block_on(get_partitions(&(), "n")).node_common.error.is_empty());
    assert!(disk_usage("/\0").is_err());
}

#[test]
fn drive_data_is_optional() {
    let fx = Fixture::new("drivehw");
    let hw = drive_hw_info("/dev/nvme0n1");
    assert_eq!((hw.major, hw.minor, hw.model.as_str()), (0, 0, ""));
    fx.write("/sys/class/block/nvme0n1/dev", "259:0\n");
    let hw = drive_hw_info("/dev/nvme0n1");
    assert_eq!((hw.major, hw.minor, hw.model.as_str(), hw.revision.as_str()), (259, 0, "", ""));
    fx.write("/sys/class/block/odd/dev", "junk");
    let odd = drive_hw_info("odd");
    assert_eq!((odd.major, odd.minor), (0, 0));
}

#[test]
fn text_helpers() {
    assert_eq!(cstr(b"eth\0junk"), "eth");
    assert_eq!(cstr(b"plain"), "plain");
    assert_eq!(read_trim("/nonexistent/file"), None);
    assert!(skip_missing(&io::Error::from(io::ErrorKind::PermissionDenied)));
    assert!(!skip_missing(&io::Error::from(io::ErrorKind::InvalidData)));
    let mut text = String::new();
    append_err(&mut text, "a".into());
    append_err(&mut text, "b".into());
    assert_eq!(text, "a, b");
}

#[test]
fn optional_unsigned_files() {
    let fx = Fixture::new("uint");
    fx.write("/sys/x/num", " 12 ").write("/sys/x/bad", "zz");
    assert_eq!(read_uint_opt("/sys/x/num").unwrap(), Some(12));
    assert_eq!(read_uint_opt("/sys/x/missing").unwrap(), None);
    assert!(read_uint_opt("/sys/x/bad").is_err());
    fx.mkdir("/sys/x/dir");
    assert!(read_uint_opt("/sys/x/dir").unwrap_err().starts_with("open /sys/x/dir"));
}

#[test]
fn the_report_of_a_real_interface_opens_a_socket_and_asks_the_kernel() {
    // The socket and the ioctl of the entry point are the real ones: an interface the kernel does
    // not know answers with its own error, and the loopback interface answers for itself.
    let missing = get_net_info("node:9000", "does-not-exist0");
    assert_eq!((missing.node_common.addr.as_str(), missing.interface.as_str()), ("node:9000", "does-not-exist0"));
    assert_eq!(missing.node_common.error, "Error getting driver info for does-not-exist0: no such device");
    assert!(missing.settings.is_none());

    let loopback = get_net_info("node:9000", "lo");
    assert_eq!((loopback.node_common.addr.as_str(), loopback.interface.as_str()), ("node:9000", "lo"));
    // Some kernels answer the driver query for loopback, this one refuses it; both answers come from the driver.
    assert!(loopback.node_common.error.is_empty() || loopback.node_common.error.starts_with("Error getting driver info for lo: "), "{loopback:?}");
}

