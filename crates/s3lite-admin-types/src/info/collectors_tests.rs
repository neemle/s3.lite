//! Unit tests of the collectors of part 05 against fixture trees of /proc, /sys and /etc.

use crate::info::collectors::append_err;
use crate::info::collectors_kauditd_running::audit_enabled;
use crate::info::collectors_kauditd_running::cstr;
use crate::info::collectors_kauditd_running::disk_usage;
use crate::info::collectors_kauditd_running::drive_hw_info;
use crate::info::collectors_kauditd_running::fs_type_name;
use crate::info::collectors_kauditd_running::in_dirs;
use std::io;
use crate::info::collectors::open_files_soft_limit;
use crate::info::collectors::parse_cpu_range;
use crate::info::collectors_kauditd_running::parse_mountinfo;
use crate::info::collectors::read_trim;
use crate::info::collectors::read_uint_opt;
use crate::info::collectors::skip_missing;
use crate::info::collectors_kauditd_running::sys_errors;
use crate::info::collectors_kauditd_running::unescape_fstab;
use crate::info::collectors::zone_name;
#[path = "collectors_tests/fake_ethtool.rs"]
mod fake_ethtool;
use super::super::sysroot::{block_on, Fixture};
use super::*;
use std::collections::HashMap;

#[test]
fn interface_reports_keep_the_socket_open_error_and_skip_the_ioctl() {
    let open_error = syscall_result(-1, || io::Error::from_raw_os_error(libc::EMFILE)).unwrap_err();
    let report = net_info_on_socket("node:9000", "eth0", Err(open_error), |_, _| {
        panic!("a failed socket open must not call the driver")
    });

    assert_eq!(report.node_common.addr, "node:9000");
    assert_eq!(report.interface, "eth0");
    assert_eq!(report.node_common.error, "too many open files");
    assert!(report.settings.is_none());
}

#[test]
fn an_interface_that_disappears_after_socket_open_reports_the_driver_failure() {
    let fixture = Fixture::new("ethtool-descriptor");
    fixture.write("/descriptor", "");
    let descriptor = std::fs::File::open(fixture.root.join("descriptor")).unwrap();
    let report = net_info_on_socket("node:9000", "eth0", Ok(descriptor.into()), |_, _| {
        syscall_result(-1, || io::Error::from_raw_os_error(libc::ENODEV)).map(|_| ())
    });

    assert_eq!(report.interface, "eth0");
    assert_eq!(report.node_common.error, "Error getting driver info for eth0: no such device");
    assert!(report.settings.is_none());
    assert_eq!(syscall_result(0, || panic!("success does not read errno")).unwrap(), 0);
}

const CPUINFO: &str = "processor\t: 0\nvendor_id\t: GenuineIntel\ncpu family\t: 6\nmodel\t\t: 85\nmodel name\t: Fixture CPU\nstepping\t: 7\nmicrocode\t: 0x1\ncpu MHz\t\t: 2400.5\ncache size\t: 1024 KB\nphysical id\t: 0\nflags\t\t: fpu vme\n\nprocessor\t: 1\nphysical id\t: 0\n\nprocessor\t: 2\nvendor_id\t: AuthenticAMD\nphysical id\t: 1\ncache size\t: junk\n\nbogus block\n";

fn cpufreq(fx: &Fixture, cpu: &str, with: &[(&str, &str)]) {
    for (f, value) in with {
        fx.write(&format!("/sys/devices/system/cpu/{cpu}/cpufreq/{f}"), value);
    }
}

const FREQ_FILES: [(&str, &str); 12] = [
    ("cpuinfo_cur_freq", "100\n"),
    ("cpuinfo_max_freq", "300\n"),
    ("cpuinfo_min_freq", "50\n"),
    ("cpuinfo_transition_latency", "7\n"),
    ("scaling_cur_freq", "110\n"),
    ("scaling_max_freq", "290\n"),
    ("scaling_min_freq", "60\n"),
    ("scaling_available_governors", "performance powersave\n"),
    ("scaling_driver", "intel_pstate\n"),
    ("scaling_governor", "powersave\n"),
    ("related_cpus", "0\n"),
    ("scaling_setspeed", "<unsupported>\n"),
];

#[test]
fn cpu_ranges_expand_and_reject_garbage() {
    assert_eq!(parse_cpu_range("0-2,5,7-8\n").unwrap(), vec![0, 1, 2, 5, 7, 8]);
    assert_eq!(parse_cpu_range("").unwrap(), Vec::<u32>::new());
    assert_eq!(parse_cpu_range("3,,4").unwrap(), vec![3, 4]);
    for bad in ["x", "4-2", "1-", "-"] {
        assert!(parse_cpu_range(bad).unwrap_err().contains("invalid CPU range"), "{}", bad);
    }
}

#[test]
fn cpufreq_stats_per_online_cpu() {
    let fx = Fixture::new("cpufreq");
    fx.write("/sys/devices/system/cpu/offline", "2\n").mkdir("/sys/devices/system/cpu/cpu2").mkdir("/sys/devices/system/cpu/cpufreq");
    cpufreq(&fx, "cpu0", &FREQ_FILES);
    fx.mkdir("/sys/devices/system/cpu/cpu1");
    let stats = get_cpu_freq_stats().unwrap();
    assert_eq!(stats.len(), 2);
    assert_eq!(stats[0].name, "0");
    assert_eq!((stats[0].cpuinfo_current_frequency, stats[0].scaling_maximum_frequency, stats[0].cpuinfo_transition_latency), (Some(100), Some(290), Some(7)));
    assert_eq!((stats[0].governor.as_str(), stats[0].driver.as_str(), stats[0].set_speed.as_str()), ("powersave", "intel_pstate", "<unsupported>"));
    assert_eq!(stats[1], CPUFreqStats::default()); // no cpufreq directory: stays zero valued, like Go
}

#[test]
fn cpufreq_errors() {
    let fx = Fixture::new("cpufreq-err");
    assert!(get_cpu_freq_stats().unwrap_err().starts_with("open /sys/devices/system/cpu/offline"));
    fx.write("/sys/devices/system/cpu/offline", "");
    assert_eq!(get_cpu_freq_stats().unwrap_err(), "could not find any cpufreq files: file does not exist");
    fx.write("/sys/devices/system/cpu/offline", "bogus").mkdir("/sys/devices/system/cpu/cpu0");
    assert!(get_cpu_freq_stats().unwrap_err().contains("invalid CPU range"));
    fx.write("/sys/devices/system/cpu/offline", "");
    cpufreq(&fx, "cpu0", &FREQ_FILES);
    fx.write("/sys/devices/system/cpu/cpu0/cpufreq/cpuinfo_cur_freq", "not a number");
    assert!(get_cpu_freq_stats().unwrap_err().starts_with("strconv.ParseUint"));
    fx.remove("/sys/devices/system/cpu/cpu0/cpufreq/cpuinfo_cur_freq");
    assert_eq!(get_cpu_freq_stats().unwrap()[0].cpuinfo_current_frequency, None); // optional counters may be missing
    fx.remove("/sys/devices/system/cpu/cpu0/cpufreq/scaling_driver");
    assert!(get_cpu_freq_stats().unwrap_err().starts_with("open /sys/devices/system/cpu/cpu0/cpufreq/scaling_driver"), "a text file is required");
    fx.remove("/sys/devices/system/cpu/cpu0/cpufreq/scaling_driver");
    assert!(get_cpu_freq_stats().unwrap_err().contains("scaling_driver")); // required ones may not
}

#[test]
fn cpus_group_processors_by_socket() {
    let fx = Fixture::new("cpus");
    fx.write("/proc/cpuinfo", CPUINFO).write("/sys/devices/system/cpu/offline", "").mkdir("/sys/devices/system/cpu/cpu0");
    cpufreq(&fx, "cpu0", &FREQ_FILES);
    let cpus = block_on(get_cp_us(&(), "n:9000"));
    assert!(cpus.node_common.error.is_empty(), "{}", cpus.node_common.error);
    assert_eq!(cpus.cp_us.len(), 2);
    let first = &cpus.cp_us[0];
    assert_eq!((first.vendor_id.as_str(), first.model_name.as_str(), first.cores, first.cache_size, first.stepping), ("GenuineIntel", "Fixture CPU", 2, 1024, 7));
    assert_eq!((first.mhz, first.flags.clone(), first.microcode.as_str()), (2400.5, vec!["fpu".to_string(), "vme".to_string()], "0x1"));
    assert_eq!((cpus.cp_us[1].vendor_id.as_str(), cpus.cp_us[1].cache_size, cpus.cp_us[1].cores), ("AuthenticAMD", 0, 1));
    assert_eq!(cpus.cpu_freq_stats.len(), 1);
    fx.remove("/sys/devices/system/cpu/offline");
    assert!(!block_on(get_cp_us(&(), "n")).node_common.error.is_empty());
    fx.remove("/proc/cpuinfo");
    assert!(block_on(get_cp_us(&(), "n")).cp_us.is_empty());
}

#[test]
fn open_file_limit_is_read_from_proc_self_limits() {
    let fx = Fixture::new("limits");
    assert!(open_files_soft_limit().unwrap_err().starts_with("open /proc/self/limits"));
    let limits = |line: &str| format!("Limit  Soft Limit  Hard Limit  Units\n{line}\nMax locked memory  8  8  bytes\n");
    fx.write("/proc/self/limits", &limits("Max open files            1024                 4096                 files"));
    assert_eq!(open_files_soft_limit().unwrap(), 1024);
    fx.write("/proc/self/limits", &limits("Max open files            unlimited            unlimited            files"));
    assert_eq!(open_files_soft_limit().unwrap(), u64::MAX);
    fx.write("/proc/self/limits", &limits("Max open files            many                 4096                 files"));
    assert!(open_files_soft_limit().unwrap_err().starts_with("strconv.ParseUint"));
    fx.write("/proc/self/limits", "nothing useful\n");
    assert_eq!(open_files_soft_limit().unwrap_err(), "couldn't parse limits");
}

#[test]
fn system_config_collects_what_affects_performance() {
    let fx = Fixture::new("sysconfig");
    fx.write("/proc/self/limits", "Max open files  65536  65536  files\n").write("/proc/cmdline", "BOOT_IMAGE=/vmlinuz root=/dev/sda1  quiet\n");
    fx.write("/sys/kernel/mm/transparent_hugepage/enabled", "always [madvise] never\n").write("/sys/kernel/mm/transparent_hugepage/defrag", "madvise\n");
    fx.write("/sys/fs/xfs/sda1/error/metadata/EIO/max_retries", "-1\n").write("/sys/fs/xfs/sda1/error/metadata/ENOSPC/max_retries", "5\n");
    fx.mkdir("/sys/fs/xfs/sda1/error/metadata/default");
    let config = block_on(get_sys_config(&(), "n"));
    assert!(config.node_common.error.is_empty(), "{}", config.node_common.error);
    assert_eq!(config.config["rlimit-max"], 65536);
    assert_eq!(config.config["proc-cmdline"], serde_json::json!(["BOOT_IMAGE=/vmlinuz", "root=/dev/sda1", "quiet"]));
    let thp = &config.config["thp-config"];
    assert_eq!((thp["enabled"].as_str(), thp["defrag"].as_str()), (Some("always [madvise] never"), Some("madvise")));
    assert!(thp["max_ptes_none_error"].as_str().unwrap().starts_with("open /sys/kernel/mm/transparent_hugepage/khugepaged/max_ptes_none"));
    let xfs = config.config["xfs-error-config"]["configs"].as_array().unwrap();
    assert_eq!(xfs.len(), 2);
    assert_eq!(xfs[0]["max_retries"], -1);
    assert!(config.config["time-info"]["time_zone"].is_string() || config.config["time-info"].is_object());
}

#[test]
fn system_config_errors_are_reported_per_part() {
    let fx = Fixture::new("sysconfig-err");
    fx.write("/sys/fs/xfs/sda1/error/metadata/EIO/max_retries", "many\n");
    let config = block_on(get_sys_config(&(), "n"));
    assert!(config.node_common.error.contains("rlimit: open /proc/self/limits"), "{}", config.node_common.error);
    assert!(config.node_common.error.contains("proc-cmdline: open /proc/cmdline"), "{}", config.node_common.error);
    assert!(config.config["xfs-error-config"]["error"].as_str().unwrap().starts_with("strconv.Atoi"));
    assert!(config.config["xfs-error-config"].get("configs").is_none());
    fx.remove("/sys/fs/xfs");
    assert!(block_on(get_sys_config(&(), "n")).config.get("xfs-error-config").is_none());
    assert_eq!(zone_name(None), "UTC");
    assert_eq!(zone_name(Some(String::new())), "UTC");
    assert_eq!(zone_name(Some("Europe/Berlin".into())), "Europe/Berlin");
}

#[test]
fn selinux_state_comes_from_its_config() {
    let fx = Fixture::new("selinux");
    let services = block_on(get_sys_services(&(), "n"));
    assert_eq!((services.services[0].name.as_str(), services.services[0].status.as_str()), (SRV_SE_LINUX, SRV_NOT_INSTALLED));
    fx.write("/etc/selinux/config", "# comment\nSELINUXTYPE=targeted\nSELINUX=enforcing\n");
    assert_eq!(block_on(get_sys_services(&(), "n")).services[0].status, "enforcing");
    fx.write("/etc/selinux/config", "SELINUXTYPE=targeted\n");
    assert_eq!(block_on(get_sys_services(&(), "n")).services[0].status, "");
    fx.remove("/etc/selinux/config").mkdir("/etc/selinux/config");
    let services = block_on(get_sys_services(&(), "n"));
    assert!(services.services.is_empty() && services.node_common.error.starts_with("open /etc/selinux/config"), "{}", services.node_common.error);
}

#[test]
fn audit_is_reported_as_a_system_error() {
    let fx = Fixture::new("syserrors");
    let errors = block_on(get_sys_errors(&(), "n"));
    assert!(errors.node_common.error.starts_with("audit: open /proc/cmdline"), "{}", errors.node_common.error);
    fx.write("/proc/cmdline", "quiet audit=1");
    assert_eq!(block_on(get_sys_errors(&(), "n")).errors, vec![SYS_ERR_AUDIT_ENABLED.to_string()]);
    fx.write("/proc/cmdline", "quiet").write("/proc/77/comm", "kauditd\n").write("/proc/78/comm", "bash\n").write("/proc/self/comm", "kauditd\n");
    assert!(audit_enabled().unwrap());
    fx.remove("/proc/77");
    assert!(!audit_enabled().unwrap());
    fx.remove("/proc");
    fx.write("/proc/cmdline", "quiet");
    fx.remove("/proc/self");
    assert!(!audit_enabled().unwrap());
    assert!(block_on(get_sys_errors(&(), "n")).errors.iter().all(|message| message != SYS_ERR_AUDIT_ENABLED));
}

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

struct FakeEthtool {
    ring: bool,
    channels: bool,
    drv: bool,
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

#[test]
fn a_process_at_its_descriptor_limit_reports_the_socket_error_of_the_interface() {
    const CHILD: &str = "S3LITE_ADMIN_TYPES_ETHTOOL_LIMIT_CHILD";
    const TEST: &str = "info::ioctl_socket_net_info::tests::a_process_at_its_descriptor_limit_reports_the_socket_error_of_the_interface";

    if std::env::var_os(CHILD).is_some() {
        // The child lowers the soft limit of its own descriptor table: the socket call can only answer EMFILE.
        let mut limits = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
        assert_eq!(unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limits) }, 0, "the child reads its own limit");
        let raised = limits.rlim_cur;
        limits.rlim_cur = 1;
        assert_eq!(unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &limits) }, 0, "the child lowers its own soft limit");

        let report = get_net_info("node:9000", "eth0");
        assert_eq!((report.node_common.addr.as_str(), report.interface.as_str()), ("node:9000", "eth0"));
        assert_eq!(report.node_common.error, "too many open files");
        assert!(report.settings.is_none());

        // The limit goes back before the child ends: it still has to write its own coverage profile.
        limits.rlim_cur = raised;
        assert_eq!(unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &limits) }, 0, "the child puts its own soft limit back");
        return;
    }

    // The descriptor table of the test process itself is left alone: the limit is lowered in a child.
    let result = std::process::Command::new(std::env::current_exe().unwrap())
        .env(CHILD, "1")
        .args(["--exact", TEST, "--test-threads=1"])
        .output()
        .unwrap();
    let output = String::from_utf8_lossy(&result.stdout);
    assert!(result.status.success() && output.contains("1 passed"), "{output}");
}
