//! Node collectors (health info): they read the real /proc and /sys of the machine running the tests, so the
//! assertions are about shape and internal consistency, plus the pure text helpers.
#![cfg(target_os = "linux")]
use s3lite_madmin::*;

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
    let c = GetCPUs(&(), "node1:9000").await;
    assert_eq!(c.NodeCommon.Addr, "node1:9000");
    assert!(!c.CPUs.is_empty(), "{:?}", c);
    assert!(c.CPUs.iter().all(|x| x.Cores >= 1));
    // cpufreq is optional (containers, VMs): either stats for every online cpu or the reason in the error field
    assert!(!c.CPUFreqStats.is_empty() || !c.NodeCommon.Error.is_empty());
    let freq = getCPUFreqStats();
    assert_eq!(freq.is_ok(), c.NodeCommon.Error.is_empty());
}

#[tokio::test]
async fn os_info_comes_from_proc_and_os_release() {
    let o = GetOSInfo(&(), "n").await;
    assert_eq!(o.NodeCommon.Addr, "n");
    assert_eq!(o.Info.OS, "linux");
    assert!(!o.Info.Hostname.is_empty() && !o.Info.KernelVersion.is_empty() && !o.Info.KernelArch.is_empty());
    assert!(o.Info.Uptime > 0 && o.Info.BootTime > 0 && o.Info.Procs > 0);
}

#[tokio::test]
async fn memory_info_is_consistent() {
    let m = GetMemInfo(&(), "n").await;
    assert!(m.NodeCommon.Error.is_empty());
    assert!(m.Total > 0 && m.Free <= m.Total && m.Used <= m.Total && m.Available <= m.Total);
    assert!(m.Limit > 0 && m.Limit <= m.Total);
}

#[tokio::test]
async fn system_config_reports_limits_time_and_kernel_command_line() {
    let c = GetSysConfig(&(), "n").await;
    assert_eq!(c.NodeCommon.Addr, "n");
    assert!(c.NodeCommon.Error.is_empty(), "{}", c.NodeCommon.Error);
    assert!(c.Config["rlimit-max"].as_u64().unwrap() > 0);
    assert!(c.Config["time-info"]["timezone"].is_string() || c.Config["time-info"].is_object());
    assert!(c.Config["thp-config"].is_object());
    assert!(c.Config["proc-cmdline"].is_array());
    assert!(serde_json::to_string(&c).unwrap().contains("\"config\""));
}

#[tokio::test]
async fn system_services_and_errors() {
    let s = GetSysServices(&(), "n").await;
    assert!(s.Services.iter().any(|x| x.Name == SrvSELinux));
    let e = GetSysErrors(&(), "n").await;
    assert_eq!(e.NodeCommon.Addr, "n");
    assert!(e.Errors.iter().all(|m| m == SysErrAuditEnabled || m == SysErrUpdatedbInstalled));
}

#[tokio::test]
async fn partitions_list_the_mounted_physical_file_systems() {
    let p = GetPartitions(&(), "n").await;
    assert!(p.NodeCommon.Error.is_empty(), "{}", p.NodeCommon.Error);
    assert!(!p.Partitions.is_empty());
    for part in &p.Partitions {
        assert!(!part.Mountpoint.is_empty() && !part.FSType.is_empty(), "{:?}", part);
        if part.Error.is_empty() {
            assert!(part.SpaceFree <= part.SpaceTotal);
        }
    }
}

#[test]
fn network_interfaces_report_driver_or_a_reason() {
    let lo = GetNetInfo("n", "lo");
    assert_eq!((lo.NodeCommon.Addr.as_str(), lo.Interface.as_str()), ("n", "lo"));
    assert!(lo.Settings.is_some() || !lo.NodeCommon.Error.is_empty());
    let missing = GetNetInfo("n", "does-not-exist0");
    assert!(missing.NodeCommon.Error.contains("Error getting driver info for does-not-exist0"), "{}", missing.NodeCommon.Error);
    let long = GetNetInfo("n", "an-interface-name-that-is-far-too-long");
    assert!(long.NodeCommon.Error.contains("name too long"), "{}", long.NodeCommon.Error);
}

#[test]
fn every_interface_of_the_machine_answers_or_explains() {
    let names: Vec<String> = std::fs::read_dir("/sys/class/net").unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
    assert!(names.iter().any(|n| n == "lo"), "{:?}", names);
    for n in names {
        let ni = GetNetInfo("n", &n);
        assert_eq!(ni.Interface, n);
        // driver info works on every interface; ring and channel parameters depend on the driver
        if ni.NodeCommon.Error.is_empty() {
            assert!(ni.Settings.is_some(), "{}", n);
        } else {
            assert!(ni.NodeCommon.Error.starts_with("Error getting "), "{}", ni.NodeCommon.Error);
        }
    }
}

#[tokio::test]
async fn process_info_describes_this_process() {
    let p = GetProcInfo(&(), "n").await;
    assert_eq!(p.PID, std::process::id() as i32);
    assert!(p.NodeCommon.Error.is_empty(), "{}", p.NodeCommon.Error);
    assert!(p.NumThreads >= 1 && p.NumFDs >= 3 && p.TGID == p.PID);
    assert!(p.MemInfo.RSS > 0 && p.MemInfo.VMS >= p.MemInfo.RSS);
    assert!(!p.Cwd.is_empty() && !p.ExecPath.is_empty() && !p.CmdLine.is_empty() && !p.Name.is_empty());
    assert!(p.CreateTime > 0 && p.CPUPercent >= 0.0 && p.MemPercent > 0.0);
    assert_eq!(p.UIDs.len(), 4);
    assert!(!p.Username.is_empty());
    assert!(["running", "sleep", "blocked", "stop", "zombie", "wait", "idle", "lock"].contains(&p.Status.as_str()), "{}", p.Status);
    assert_eq!(p.MemMaps.len(), 1);
}
