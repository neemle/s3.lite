//! Unit tests of the OS and memory collectors against fixture trees.
use super::super::sysroot::{block_on, Fixture};
use super::*;

fn os_release(id: &str) -> String {
    format!("NAME=\"Fixture Linux\"\nID={id}\nVERSION_ID='12'\n# comment line\n")
}

#[test]
fn os_info_reads_proc_and_os_release() {
    let fx = Fixture::new("osinfo");
    fx.write("/etc/os-release", &os_release("ubuntu")).write("/proc/uptime", "123.45 99.0\n").write("/proc/stat", "cpu 1 2 3\nbtime 1700000000\n");
    fx.write("/proc/sys/kernel/hostname", "fixture-host\n").write("/proc/sys/kernel/osrelease", "6.1.0-test\n").write("/etc/machine-id", "abc123\n");
    fx.mkdir("/proc/1").mkdir("/proc/22").mkdir("/proc/self");
    let info = block_on(get_os_info(&(), "n:9000"));
    assert_eq!(info.node_common.addr, "n:9000");
    let i = &info.info;
    assert_eq!((i.hostname.as_str(), i.uptime, i.boot_time, i.procs), ("fixture-host", 123, 1_700_000_000, 2));
    assert_eq!((i.platform.as_str(), i.platform_family.as_str(), i.platform_version.as_str(), i.kernel_version.as_str()), ("ubuntu", "debian", "12", "6.1.0-test"));
    assert_eq!((i.os.as_str(), i.host_id.as_str()), ("linux", "abc123"));
    assert!(!i.kernel_arch.is_empty());
    fx.write("/sys/class/dmi/id/product_uuid", "uuid-1\n");
    assert_eq!(block_on(get_os_info(&(), "n")).info.host_id, "uuid-1");
}

#[test]
fn platform_families() {
    let fx = Fixture::new("families");
    let families = [
        ("debian", "debian"),
        ("fedora", "fedora"),
        ("rocky", "rhel"),
        ("amzn", "rhel"),
        ("sles", "suse"),
        ("alpine", "alpine"),
        ("manjaro", "arch"),
        ("nixos", ""),
    ];
    for (id, family) in families {
        fx.write("/etc/os-release", &os_release(id));
        let info = block_on(get_os_info(&(), "n"));
        assert_eq!((info.info.platform.as_str(), info.info.platform_family.as_str()), (id, family));
    }
    fx.remove("/etc/os-release");
    let info = block_on(get_os_info(&(), "n"));
    assert_eq!((info.info.platform.as_str(), info.info.platform_family.as_str(), info.info.hostname.as_str()), ("", "", ""));
    fx.write("/.dockerenv", "");
    let info = block_on(get_os_info(&(), "n"));
    assert_eq!((info.info.virtualization_system.as_str(), info.info.virtualization_role.as_str()), ("docker", "guest"));
}

const MEMINFO: &str = "MemTotal:       1000 kB\nMemFree:         100 kB\nMemAvailable:    400 kB\nBuffers:          50 kB\nCached:          200 kB\nSReclaimable:     30 kB\nShmem:            20 kB\nSwapTotal:       500 kB\nSwapFree:        400 kB\nGarbage line\nBroken: x kB\n";

#[test]
fn meminfo_sample_parses_kibibytes_and_zero_values() {
    let entries = parse_meminfo("MemTotal: 8192 kB\r\n MemFree :\t 512 kB\r\nSwapTotal: 0 kB\r\n");
    assert_eq!(entries, HashMap::from([("MemTotal", 8_388_608), ("MemFree", 524_288), ("SwapTotal", 0)]));
}

#[test]
fn meminfo_keeps_the_last_valid_measurement_and_skips_unreadable_lines() {
    let entries = parse_meminfo(concat!(
        "Cached: 10 kB\n",
        "no key/value separator\n",
        "SwapFree: unknown kB\n",
        "Cached: 12 kB\n",
        "Cached: not reported\n",
        "Buffers: -1 kB\n",
        "Shmem: 1 MB\n",
        "SReclaimable: 2 kB\n",
    ));
    assert_eq!(entries, HashMap::from([("Cached", 12_288), ("SReclaimable", 2048)]));
    assert!(parse_meminfo("").is_empty());
}

#[test]
fn memory_info_from_proc_meminfo() {
    let fx = Fixture::new("meminfo");
    fx.write("/proc/meminfo", MEMINFO);
    let memory = block_on(get_mem_info(&(), "n"));
    assert!(memory.node_common.error.is_empty());
    assert_eq!((memory.total, memory.free, memory.available, memory.buffers, memory.cache, memory.shared), (1_024_000, 102_400, 409_600, 51_200, 204_800, 20_480));
    assert_eq!((memory.swap_space_total, memory.swap_space_free), (512_000, 409_600));
    assert_eq!(memory.used, 1_024_000 - 102_400 - 51_200 - (204_800 + 30_720));
    assert_eq!(memory.limit, memory.total);
    // without MemAvailable the figure is derived
    fx.write("/proc/meminfo", &MEMINFO.replace("MemAvailable:    400 kB\n", ""));
    assert_eq!(block_on(get_mem_info(&(), "n")).available, 102_400 + 51_200 + 204_800 + 30_720);
}

#[test]
fn the_cgroup_limit_replaces_the_total_when_smaller() {
    let fx = Fixture::new("cgroup");
    fx.write("/proc/meminfo", MEMINFO).write("/sys/fs/cgroup/memory.max", "500000\n");
    assert_eq!(block_on(get_mem_info(&(), "n")).limit, 500_000);
    fx.write("/sys/fs/cgroup/memory.max", "max\n");
    assert_eq!(block_on(get_mem_info(&(), "n")).limit, 1_024_000);
    fx.write("/sys/fs/cgroup/memory.max", "99999999999\n");
    assert_eq!(block_on(get_mem_info(&(), "n")).limit, 1_024_000);
    fx.remove("/sys/fs/cgroup/memory.max").write("/sys/fs/cgroup/memory/memory.limit_in_bytes", "4096\n");
    assert_eq!(block_on(get_mem_info(&(), "n")).limit, 4096);
    fx.remove("/proc/meminfo");
    let memory = block_on(get_mem_info(&(), "n"));
    assert!(!memory.node_common.error.is_empty());
    assert_eq!(memory.total, 0);
}

#[test]
fn the_cgroup_v2_limit_takes_precedence_over_a_legacy_memory_file() {
    let fixture = Fixture::new("hybrid-cgroup");
    fixture.write("/proc/meminfo", MEMINFO)
        .write("/sys/fs/cgroup/memory/memory.limit_in_bytes", "16384\n")
        .write("/sys/fs/cgroup/memory.max", "524288\n");
    assert_eq!(block_on(get_mem_info(&(), "node")).limit, 524_288);

    fixture.write("/sys/fs/cgroup/memory.max", "max\n");
    let unlimited = block_on(get_mem_info(&(), "node"));
    assert_eq!(unlimited.limit, 1_024_000);
    assert_eq!(unlimited.limit, unlimited.total);
}
