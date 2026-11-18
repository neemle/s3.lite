//! Node collectors (health info): they read the real /proc and /sys of the machine running the tests, so the
//! assertions are about shape and internal consistency, plus the pure text helpers.
use s3lite_admin_types::*;

#[test]
fn go_style_io_errors() {
    let e = std::io::Error::from_raw_os_error(2);
    assert_eq!(go_errno_text(&e), "no such file or directory");
    assert_eq!(go_io_err("open", "/nope", &e), "open /nope: no such file or directory");
    let custom = std::io::Error::new(std::io::ErrorKind::Other, "Boom");
    assert_eq!(go_errno_text(&custom), "boom");
    assert_eq!(go_errno_text(&std::io::Error::new(std::io::ErrorKind::Other, "")), "");
}

#[tokio::test]
async fn cpus_come_from_proc_cpuinfo() {
    let c = get_cp_us(&(), "node1:9000").await;
    assert_eq!(c.node_common.addr, "node1:9000");
    assert!(!c.cp_us.is_empty(), "{c:?}");
    assert!(c.cp_us.iter().all(|x| x.cores >= 1));
    // cpufreq is optional (containers, VMs): either stats for every online cpu or the reason in the error field
    assert!(!c.cpu_freq_stats.is_empty() || !c.node_common.error.is_empty());
    let freq = get_cpu_freq_stats();
    assert_eq!(freq.is_ok(), c.node_common.error.is_empty());
}

#[tokio::test]
async fn os_info_comes_from_proc_and_os_release() {
    let o = get_os_info(&(), "n").await;
    assert_eq!(o.node_common.addr, "n");
    assert_eq!(o.info.os, "linux");
    assert!(!o.info.hostname.is_empty() && !o.info.kernel_version.is_empty() && !o.info.kernel_arch.is_empty());
    assert!(o.info.uptime > 0 && o.info.boot_time > 0 && o.info.procs > 0);
}

#[tokio::test]
async fn memory_info_is_consistent() {
    let m = get_mem_info(&(), "n").await;
    assert!(m.node_common.error.is_empty());
    assert!(m.total > 0 && m.free <= m.total && m.used <= m.total && m.available <= m.total);
    assert!(m.limit > 0 && m.limit <= m.total);
}

#[tokio::test]
async fn system_config_reports_limits_time_and_kernel_command_line() {
    let c = get_sys_config(&(), "n").await;
    assert_eq!(c.node_common.addr, "n");
    assert!(c.node_common.error.is_empty(), "{}", c.node_common.error);
    assert!(c.config["rlimit-max"].as_u64().unwrap() > 0);
    assert!(c.config["time-info"]["timezone"].is_string() || c.config["time-info"].is_object());
    assert!(c.config["thp-config"].is_object());
    assert!(c.config["proc-cmdline"].is_array());
    assert!(serde_json::to_string(&c).unwrap().contains("\"config\""));
}

#[tokio::test]
async fn system_services_and_errors() {
    let s = get_sys_services(&(), "n").await;
    assert!(s.services.iter().any(|x| x.name == SRV_SE_LINUX));
    let e = get_sys_errors(&(), "n").await;
    assert_eq!(e.node_common.addr, "n");
    assert!(e.errors.iter().all(|m| m == SYS_ERR_AUDIT_ENABLED || m == SYS_ERR_UPDATEDB_INSTALLED));
}

#[tokio::test]
async fn partitions_list_the_mounted_physical_file_systems() {
    let p = get_partitions(&(), "n").await;
    assert!(p.node_common.error.is_empty(), "{}", p.node_common.error);
    assert!(!p.partitions.is_empty());
    for part in &p.partitions {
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
    let names: Vec<String> = std::fs::read_dir("/sys/class/net").unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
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
    let p = get_proc_info(&(), "n").await;
    assert_eq!(p.pid, std::process::id() as i32);
    assert!(p.node_common.error.is_empty(), "{}", p.node_common.error);
    assert!(p.num_threads >= 1 && p.num_f_ds >= 3 && p.tgid == p.pid);
    assert!(p.mem_info.rss > 0 && p.mem_info.vms >= p.mem_info.rss);
    assert!(!p.cwd.is_empty() && !p.exec_path.is_empty() && !p.cmd_line.is_empty() && !p.name.is_empty());
    assert!(p.create_time > 0 && p.cpu_percent >= 0.0 && p.mem_percent > 0.0);
    assert_eq!(p.ui_ds.len(), 4);
    assert!(!p.username.is_empty());
    assert!(["running", "sleep", "blocked", "stop", "zombie", "wait", "idle", "lock"].contains(&p.status.as_str()), "{}", p.status);
    assert_eq!(p.mem_maps.len(), 1);
}
