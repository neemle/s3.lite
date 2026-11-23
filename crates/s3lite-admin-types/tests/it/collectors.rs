//! Node collectors (health info): they read the real /proc and /sys of the machine running the tests, so the
//! assertions are about shape and internal consistency, plus the pure text helpers.
use s3lite_admin_types::info::{
    SRV_SE_LINUX, SYS_ERR_AUDIT_ENABLED, SYS_ERR_UPDATEDB_INSTALLED, get_cp_us, get_cpu_freq_stats,
    get_mem_info, get_net_info, get_os_info, get_partitions, get_proc_info, get_sys_config,
    get_sys_errors, get_sys_services, go_errno_text, go_io_err, mem_info, os_info, partitions,
    proc_info, sys_config, sys_errors, sys_services,
};
use base64::Engine as _;

#[test]
fn go_style_io_errors() {
    let raw_os_error = std::io::Error::from_raw_os_error(2);
    assert_eq!(go_errno_text(&raw_os_error), "no such file or directory");
    assert_eq!(go_io_err("open", "/nope", &raw_os_error), "open /nope: no such file or directory");
    let custom = std::io::Error::new(std::io::ErrorKind::Other, "Boom");
    assert_eq!(go_errno_text(&custom), "boom");
    assert_eq!(go_errno_text(&std::io::Error::new(std::io::ErrorKind::Other, "")), "");
}

#[tokio::test]
async fn cpus_come_from_proc_cpuinfo() {
    let cp_us = get_cp_us(&(), "node1:9000").await;
    assert_eq!(cp_us.node_common.addr, "node1:9000");
    assert!(!cp_us.cp_us.is_empty(), "{cp_us:?}");
    assert!(cp_us.cp_us.iter().all(|x| x.cores >= 1));
    // cpufreq is optional (containers, VMs): either stats for every online cpu or the reason in the error field
    assert!(!cp_us.cpu_freq_stats.is_empty() || !cp_us.node_common.error.is_empty());
    let freq = get_cpu_freq_stats();
    assert_eq!(freq.is_ok(), cp_us.node_common.error.is_empty());
}

#[tokio::test]
async fn os_info_comes_from_proc_and_os_release() {
    let os_info = get_os_info(&(), "n").await;
    assert_eq!(os_info.node_common.addr, "n");
    assert_eq!(os_info.info.os, "linux");
    assert!(!os_info.info.hostname.is_empty() && !os_info.info.kernel_version.is_empty() && !os_info.info.kernel_arch.is_empty());
    assert!(os_info.info.uptime > 0 && os_info.info.boot_time > 0 && os_info.info.procs > 0);
}

#[tokio::test]
async fn memory_info_is_consistent() {
    let mem_info = get_mem_info(&(), "n").await;
    assert!(mem_info.node_common.error.is_empty());
    assert!(mem_info.total > 0 && mem_info.free <= mem_info.total && mem_info.used <= mem_info.total && mem_info.available <= mem_info.total);
    assert!(mem_info.limit > 0 && mem_info.limit <= mem_info.total);
}

#[tokio::test]
async fn system_config_reports_limits_time_and_kernel_command_line() {
    let sys_config = get_sys_config(&(), "n").await;
    assert_eq!(sys_config.node_common.addr, "n");
    assert!(sys_config.node_common.error.is_empty(), "{}", sys_config.node_common.error);
    assert!(sys_config.config["rlimit-max"].as_u64().unwrap() > 0);
    assert!(sys_config.config["time-info"]["timezone"].is_string() || sys_config.config["time-info"].is_object());
    assert!(sys_config.config["thp-config"].is_object());
    assert!(sys_config.config["proc-cmdline"].is_array());
    assert!(serde_json::to_string(&sys_config).unwrap().contains("\"config\""));
}

#[tokio::test]
async fn system_services_and_errors() {
    let sys_services = get_sys_services(&(), "n").await;
    assert!(sys_services.services.iter().any(|x| x.name == SRV_SE_LINUX));
    let sys_errors = get_sys_errors(&(), "n").await;
    assert_eq!(sys_errors.node_common.addr, "n");
    assert!(sys_errors.errors.iter().all(|message| message == SYS_ERR_AUDIT_ENABLED || message == SYS_ERR_UPDATEDB_INSTALLED));
}

#[tokio::test]
async fn partitions_list_the_mounted_physical_file_systems() {
    let partitions = get_partitions(&(), "n").await;
    assert!(partitions.node_common.error.is_empty(), "{}", partitions.node_common.error);
    assert!(!partitions.partitions.is_empty());
    for part in &partitions.partitions {
        assert!(!part.mountpoint.is_empty() && !part.fs_type.is_empty(), "{part:?}");
        if part.error.is_empty() {
            assert!(part.space_free <= part.space_total);
        }
    }
}

#[test]
fn network_interfaces_report_driver_or_a_reason() {
    let lo = get_net_info("n", "lo");
    assert_eq!((lo.node_common.addr.as_str(), lo.interface.as_str()), ("n", "lo"));
    assert!(lo.settings.is_some() || !lo.node_common.error.is_empty());
    let missing = get_net_info("n", "does-not-exist0");
    assert!(missing.node_common.error.contains("Error getting driver info for does-not-exist0"), "{}", missing.node_common.error);
    let long = get_net_info("n", "an-interface-name-that-is-far-too-long");
    assert!(long.node_common.error.contains("name too long"), "{}", long.node_common.error);
}

#[test]
fn every_interface_of_the_machine_answers_or_explains() {
    let names: Vec<String> = std::fs::read_dir("/sys/class/net").unwrap().flatten().map(|entry| entry.file_name().to_string_lossy().to_string()).collect();
    assert!(names.iter().any(|n| n == "lo"), "{names:?}");
    for n in names {
        let ni = get_net_info("n", &n);
        assert_eq!(ni.interface, n);
        // driver info works on every interface; ring and channel parameters depend on the driver
        if ni.node_common.error.is_empty() {
            assert!(ni.settings.is_some(), "{}", n);
        } else {
            assert!(ni.node_common.error.starts_with("Error getting "), "{}", ni.node_common.error);
        }
    }
}

#[tokio::test]
async fn process_info_describes_this_process() {
    let proc_info = get_proc_info(&(), "n").await;
    assert_eq!(proc_info.pid, std::process::id() as i32);
    assert!(proc_info.node_common.error.is_empty(), "{}", proc_info.node_common.error);
    assert!(proc_info.num_threads >= 1 && proc_info.num_f_ds >= 3 && proc_info.tgid == proc_info.pid);
    assert!(proc_info.mem_info.rss > 0 && proc_info.mem_info.vms >= proc_info.mem_info.rss);
    assert!(!proc_info.cwd.is_empty() && !proc_info.exec_path.is_empty() && !proc_info.cmd_line.is_empty() && !proc_info.name.is_empty());
    assert!(proc_info.create_time > 0 && proc_info.cpu_percent >= 0.0 && proc_info.mem_percent > 0.0);
    assert_eq!(proc_info.ui_ds.len(), 4);
    assert!(!proc_info.username.is_empty());
    assert!(["running", "sleep", "blocked", "stop", "zombie", "wait", "idle", "lock"].contains(&proc_info.status.as_str()), "{}", proc_info.status);
    assert_eq!(proc_info.mem_maps.len(), 1);
}
