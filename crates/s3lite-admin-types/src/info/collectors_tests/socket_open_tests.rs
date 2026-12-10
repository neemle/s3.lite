use super::*;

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
    assert_eq!(stats[1], CPUFreqStats::default()); // no cpufreq directory: stays zero valued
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
