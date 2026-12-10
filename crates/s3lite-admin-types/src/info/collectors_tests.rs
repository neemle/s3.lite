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

#[path = "collectors_tests/fake_ethtool.rs"]
mod fake_ethtool;
use super::super::sysroot::{block_on, Fixture};
use super::*;
use std::collections::HashMap;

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

struct FakeEthtool {
    ring: bool,
    channels: bool,
    drv: bool,
}

#[path = "collectors_tests/socket_open_tests.rs"]
mod socket_open_tests;
#[path = "collectors_tests/error_mount_tests.rs"]
mod error_mount_tests;
