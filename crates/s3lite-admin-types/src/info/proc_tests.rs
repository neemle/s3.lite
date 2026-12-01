//! Unit tests of the process collector against a fixture /proc.

use crate::info::proc_info::Process;
use crate::info::proc_info::boot_time;
use crate::info::proc_info::clock_ticks;
use crate::info::proc_info::cpu_percent_of;
use crate::info::proc_info::create_time_of;
use crate::info::proc_info::mem_total;
use crate::info::proc_info::memory_percent_of;
use crate::info::proc_info::page_size;
use crate::info::proc_info::parse_ids;
use crate::info::proc_info::stat_u64;
use crate::info::proc_info::status_name;
use crate::info::proc_info::times_total;
use crate::info::proc_info::user_name;
use super::super::sysroot::{block_on, Fixture};
use super::*;

const PID: i32 = 4242;

/// A /proc/<pid>/stat line: comm may contain spaces and parentheses, fields 3.. follow the last `)`.
fn stat_line(state: char, ppid: i32, pgrp: i32, tpgid: i32, start_ticks: u64) -> String {
    let mut f = vec!["0".to_string(); 50];
    f[0] = state.to_string(); // 3 state
    f[1] = ppid.to_string(); // 4 ppid
    f[2] = pgrp.to_string(); // 5 pgrp
    f[5] = tpgid.to_string(); // 8 tpgid
    f[7] = "11".into(); // 10 minflt
    f[8] = "12".into(); // 11 cminflt
    f[9] = "13".into(); // 12 majflt
    f[10] = "14".into(); // 13 cmajflt
    f[11] = "200".into(); // 14 utime
    f[12] = "100".into(); // 15 stime
    f[15] = "15".into(); // 18 raw scheduler priority
    f[16] = "-5".into(); // 19 nice
    f[19] = start_ticks.to_string(); // 22 starttime
    f[39] = "50".into(); // 42 delayacct_blkio_ticks
    format!("{} (my (weird) proc) {}\n", PID, f.join(" "))
}

fn full_fixture(name: &str) -> Fixture {
    let fx = Fixture::new(name);
    let pid = format!("/proc/{PID}");
    fx.write("/proc/stat", "btime 1000\n").write("/proc/meminfo", "MemTotal: 1024 kB\n");
    fx.write(&format!("{pid}/stat"), &stat_line('S', 1, 7, 7, 10));
    fx.write(&format!("{pid}/status"), "Name:\tfixture\nTgid:\t4242\nState:\tS (sleeping)\nUid:\t1000\t1000\t1000\t1000\nGid:\t100\t100\t100\t100\nThreads:\t9\nvoluntary_ctxt_switches:\t5\nnonvoluntary_ctxt_switches:\t6\n");
    fx.write(&format!("{pid}/statm"), "300 100 5 1 0 50 0\n").write(&format!("{pid}/io"), "syscr: 1\nsyscw: 2\nread_bytes: 3\nwrite_bytes: 4\ncancelled: 9\nnot a pair\n");
    fx.write(&format!("{pid}/smaps_rollup"), "Rss: 10 kB\nPss: 9 kB\nSize: 20 kB\nSwap: 1 kB\nShared_Clean: 2 kB\nShared_Dirty: 3 kB\nPrivate_Clean: 4 kB\nPrivate_Dirty: 5 kB\nReferenced: 6 kB\nAnonymous: 7 kB\nKernelPageSize: 4 kB\nVmFlags: rd ex\nnoise\n");
    fx.write(&format!("{pid}/cmdline"), "/usr/bin/fixture\0--flag\0value\0").mkdir(&format!("{pid}/fd"));
    fx.write("/etc/passwd", "root:x:0:0:root:/root:/bin/sh\nshort:line\nbob:x:1000:1000::/home/bob:/bin/sh\n");
    fx
}

#[test]
fn status_letters_map_to_names() {
    for (code, n) in [("R", "running"), ("S (sleeping)", "sleep"), ("D", "blocked"), ("T", "stop"), ("t", "stop"), ("Z", "zombie"), ("W", "wait"), ("I", "idle"), ("L", "lock"), ("X", ""), ("", "")] {
        assert_eq!(status_name(code), n, "{code}");
    }
}

#[test]
fn small_parsers() {
    assert_eq!(parse_ids(None), Vec::<i32>::new());
    assert_eq!(parse_ids(Some(&"1 2\t3 x".to_string())), vec![1, 2, 3]);
    assert_eq!(stat_u64(&["1".to_string()], 3), 1);
    assert_eq!(stat_u64(&[], 9), 0);
    assert_eq!(stat_u64(&["x".to_string()], 3), 0);
    let times = ProcTimesStat { user: 1.0, system: 2.0, idle: 3.0, nice: 4.0, iowait: 5.0, irq: 6.0, softirq: 7.0, steal: 8.0, ..Default::default() };
    assert_eq!(times_total(&times), 36.0);
    assert!(clock_ticks() > 0.0 && page_size() >= 4096);
}

#[test]
fn proc_ids_keep_valid_values_in_order_and_skip_unreadable_ids() {
    let input = "1000\t1001  unavailable   2147483647 2147483648 1000".to_owned();
    assert_eq!(parse_ids(Some(&input)), [1000, 1001, i32::MAX, 1000]);
    assert!(parse_ids(Some(&String::new())).is_empty());
    assert!(parse_ids(None).is_empty());
}

#[test]
fn proc_stat_reads_linux_field_numbers_and_returns_zero_for_missing_values() {
    let fields = ["S", "7", "800", "-1", "unknown"].map(str::to_owned);
    assert_eq!(stat_u64(&fields, 4), 7);
    assert_eq!(stat_u64(&fields, 5), 800);
    assert_eq!(stat_u64(&fields, 6), 0);
    assert_eq!(stat_u64(&fields, 7), 0);
    assert_eq!(stat_u64(&fields, 22), 0);
}

#[test]
fn proc_cpu_total_sums_accounted_fields_without_double_counting_guest_times() {
    let sample = ProcTimesStat {
        user: 2.5, system: 1.5, idle: 4.0, nice: 0.5, iowait: 1.0,
        irq: 2.0, softirq: 0.25, steal: 0.25, guest: 2.0, guest_nice: 0.5,
        ..Default::default()
    };
    assert_eq!(times_total(&sample), 12.0);
    assert_eq!(times_total(&ProcTimesStat::default()), 0.0);
}

#[test]
fn process_paths_use_the_thread_local_root_then_restore_the_default() {
    use super::super::sysroot::use_root;

    let process = Process::new(PID);
    assert_eq!(process.path("status"), "/proc/4242/status");
    {
        let _root = use_root(std::path::Path::new("/memory-collector"));
        assert_eq!(process.path("status"), "/memory-collector/proc/4242/status");
        assert_eq!(process.path("stat"), "/memory-collector/proc/4242/stat");
    }
    assert_eq!(process.path("status"), "/proc/4242/status");
}

#[test]
fn process_statistics_are_read_from_proc() {
    let fx = full_fixture("procstats");
    assert_eq!(Process::new(PID).stat().unwrap()[0], "S");
    assert!(Process::new(1).stat().unwrap_err().contains("/proc/1/stat"));
    fx.write("/proc/5/stat", "no paren here");
    assert_eq!(Process::new(5).stat().unwrap_err(), "invalid stat");
    assert_eq!(boot_time(), 1000);
    let times = Process::new(PID).times().unwrap();
    let hz = clock_ticks();
    assert_eq!((times.user, times.system, times.iowait), (200.0 / hz, 100.0 / hz, 50.0 / hz));
    let stat = Process::new(PID).stat().unwrap();
    assert_eq!(create_time_of(&stat), ((10.0 / hz) as i64 + 1000) * 1000);
    assert!(cpu_percent_of(&stat) > 0.0);
    // a process "created in the future" has no meaningful rate
    fx.write(&format!("/proc/{PID}/stat"), &stat_line('S', 1, 7, 7, 9_999_999_999_999));
    assert_eq!(cpu_percent_of(&Process::new(PID).stat().unwrap()), 0.0);
}

#[test]
fn io_and_memory_counters() {
    let _fx = full_fixture("procio");
    let io = Process::new(PID).io_counters().unwrap();
    assert_eq!((io.read_count, io.write_count, io.read_bytes, io.write_bytes), (1, 2, 3, 4));
    assert!(Process::new(1).io_counters().is_err());
    let ps = page_size();
    let mi = Process::new(PID).memory_info().unwrap();
    assert_eq!((mi.vms, mi.rss), (300 * ps, 100 * ps));
    assert!(Process::new(1).memory_info().is_err());
}

#[test]
fn memory_maps_percent_and_status_files() {
    let _fx = full_fixture("procfiles");
    let ps = page_size();
    let maps = Process::new(PID).memory_maps().unwrap();
    assert_eq!((maps[0].size, maps[0].rss, maps[0].pss, maps[0].swap, maps[0].shared_clean, maps[0].shared_dirty), (20, 10, 9, 1, 2, 3));
    assert_eq!((maps[0].private_clean, maps[0].private_dirty, maps[0].referenced, maps[0].anonymous), (4, 5, 6, 7));
    assert_eq!(mem_total(), 1024 * 1024);
    let pct = memory_percent_of(Process::new(PID).memory_info().unwrap().rss);
    assert!((pct as f64 - 100.0 * (100 * ps) as f64 / (1024.0 * 1024.0)).abs() < 0.01);
    let state = Process::new(PID).status().unwrap();
    assert_eq!((state["Name"].as_str(), state["Threads"].as_str()), ("fixture", "9"));
    assert!(Process::new(1).status().is_err());
}

#[test]
fn smaps_is_the_fallback_of_the_rollup() {
    let fx = full_fixture("smaps");
    fx.remove(&format!("/proc/{PID}/smaps_rollup")).write(&format!("/proc/{PID}/smaps"), "Rss: 3 kB\n");
    assert_eq!(Process::new(PID).memory_maps().unwrap()[0].rss, 3);
    fx.remove(&format!("/proc/{PID}/smaps"));
    assert!(Process::new(PID).memory_maps().is_err());
}

#[test]
fn users_children_and_connections() {
    let fx = full_fixture("procrel");
    assert_eq!(user_name(0), "root");
    assert_eq!(user_name(1000), "bob");
    assert_eq!(user_name(31337), "<non-root>");
    fx.write("/proc/4300/stat", &stat_line('S', PID, 1, 1, 1)).write("/proc/4301/stat", &stat_line('S', PID, 1, 1, 1)).write("/proc/4302/stat", &stat_line('S', 1, 1, 1, 1));
    fx.write("/proc/notanumber/stat", "x");
    assert_eq!(Process::new(PID).children(), vec![4300, 4301]);
    assert_eq!(Process::new(PID).socket_inodes().len(), 0);
    assert_eq!(Process::new(PID).num_connections(), 0);
}

#[test]
fn socket_links_count_as_connections() {
    let fx = full_fixture("procsock");
    let fd = fx.root.join(format!("proc/{PID}/fd"));
    std::os::unix::fs::symlink("socket:[555]", fd.join("3")).unwrap();
    std::os::unix::fs::symlink("/dev/null", fd.join("4")).unwrap();
    fx.write("/proc/net/tcp", "header\n 0: a b 0A c d e 1000 0 555 1\n 1: a b 0A c d e 1000 0 999 1\n 2: short\n");
    assert_eq!(Process::new(PID).socket_inodes(), std::collections::HashSet::from(["555".to_string()]));
    assert_eq!(Process::new(PID).num_connections(), 1);
}

#[test]
fn process_info_of_a_fixture_process() {
    let fx = full_fixture("procinfo");
    let root = fx.root.clone();
    std::os::unix::fs::symlink(root.join("cwd-target"), root.join(format!("proc/{PID}/cwd"))).unwrap();
    std::os::unix::fs::symlink("/usr/bin/fixture", root.join(format!("proc/{PID}/exe"))).unwrap();
    let mut info = ProcInfo::default();
    Process::new(PID).fill_identity(&mut info).unwrap();
    assert!(!info.is_background && info.cmd_line == "/usr/bin/fixture --flag value" && info.exec_path == "/usr/bin/fixture");
    assert!(info.cwd.ends_with("cwd-target") && info.create_time > 0 && info.num_connections == 0 && info.children_pi_ds.is_empty());
    Process::new(PID).fill_resources(&mut info).unwrap();
    assert_eq!((info.name.as_str(), info.gi_ds.clone(), info.is_running, info.io_counters.write_bytes), ("fixture", vec![100; 4], true, 4));
    Process::new(PID).fill_counters(&mut info).unwrap();
    assert_eq!((info.nice, info.num_threads, info.tgid, info.ppid, info.status.as_str(), info.num_f_ds), (-5, 9, PID, 1, "sleep", 0));
    assert_eq!((info.num_ctx_switches.voluntary, info.num_ctx_switches.involuntary), (5, 6));
    assert_eq!((info.page_faults.minor_faults, info.page_faults.child_minor_faults, info.page_faults.major_faults, info.page_faults.child_major_faults), (11, 12, 13, 14));
    Process::new(PID).fill_owner(&mut info).unwrap();
    assert_eq!((info.ui_ds.clone(), info.username.as_str()), (vec![1000; 4], "bob"));
    assert!(info.times.user > 0.0);
    // foreground process group differs from the terminal's: background
    fx.write(&format!("/proc/{PID}/stat"), &stat_line('R', 1, 7, 8, 10));
    Process::new(PID).fill_identity(&mut info).unwrap();
    assert!(info.is_background);
}

/// A fixture in which the process under inspection (this one) has the files of the PID fixture.
fn fixture_of_self(name: &str) -> (Fixture, i32) {
    let fx = full_fixture(name);
    let me = std::process::id() as i32;
    // the process under inspection is this one: copy the files of the PID fixture to its entry
    for f in ["stat", "status", "statm", "io", "smaps_rollup", "cmdline"] {
        let from = fx.root.join(format!("proc/{PID}/{f}"));
        let to = fx.root.join(format!("proc/{me}/{f}"));
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(from, to).unwrap();
    }
    std::fs::create_dir_all(fx.root.join(format!("proc/{me}/fd"))).unwrap();
    (fx, me)
}

fn link_cwd_and_exe(fx: &Fixture, me: i32) {
    std::os::unix::fs::symlink("/tmp", fx.root.join(format!("proc/{me}/cwd"))).unwrap();
    std::os::unix::fs::symlink("/usr/bin/fixture", fx.root.join(format!("proc/{me}/exe"))).unwrap();
}

#[test]
fn a_process_health_report_preserves_negative_nice() {
    let (fixture, pid) = fixture_of_self("proc-nice");
    link_cwd_and_exe(&fixture, pid);

    let report = block_on(get_proc_info(&(), "node:9000"));
    assert!(report.node_common.error.is_empty(), "{}", report.node_common.error);
    assert_eq!(report.nice, -5);
}

#[test]
fn a_missing_cwd_or_exe_is_reported_not_fatal() {
    let (fx, me) = fixture_of_self("procerr-links");
    let broken = block_on(get_proc_info(&(), "n"));
    assert_eq!(broken.pid, me);
    assert!(broken.node_common.error.starts_with("readlink ") && broken.node_common.error.contains("cwd"), "{}", broken.node_common.error);
    std::os::unix::fs::symlink("/tmp", fx.root.join(format!("proc/{me}/cwd"))).unwrap();
    assert!(block_on(get_proc_info(&(), "n")).node_common.error.contains("exe"));
    std::os::unix::fs::symlink("/usr/bin/fixture", fx.root.join(format!("proc/{me}/exe"))).unwrap();
    let ok = block_on(get_proc_info(&(), "n:9000"));
    assert_eq!(ok.node_common.addr, "n:9000");
    assert!(ok.node_common.error.is_empty(), "{}", ok.node_common.error);
    assert_eq!(ok.name, "fixture");
}

#[test]
fn a_missing_io_status_or_stat_file_is_reported_not_fatal() {
    let (fx, me) = fixture_of_self("procerr-files");
    link_cwd_and_exe(&fx, me);
    fx.remove(&format!("/proc/{me}/io"));
    assert!(block_on(get_proc_info(&(), "n")).node_common.error.contains("/io"));
    fx.remove(&format!("/proc/{me}/status"));
    assert!(block_on(get_proc_info(&(), "n")).node_common.error.contains("/status"));
    fx.remove(&format!("/proc/{me}/stat"));
    assert!(block_on(get_proc_info(&(), "n")).node_common.error.contains("/stat"));
}

#[test]
fn a_file_of_the_process_that_is_missing_fails_the_step_that_reads_it() {
    for missing in ["stat", "status", "statm", "io", "smaps_rollup", "cmdline"] {
        let (fx, me) = fixture_of_self(&format!("procmiss-{missing}"));
        link_cwd_and_exe(&fx, me);
        fx.remove(&format!("/proc/{me}/{missing}"));
        let process = Process::new(me);
        let mut info = ProcInfo::default();
        let steps: [fn(&Process, &mut ProcInfo) -> Res<()>; 4] = [Process::fill_identity, Process::fill_resources, Process::fill_counters, Process::fill_owner];
        let errors: Vec<String> = steps.iter().filter_map(|step| step(&process, &mut info).err()).collect();
        // without its rollup the maps are read from smaps, which is missing as well
        let reported = if missing == "smaps_rollup" { "smaps" } else { missing };
        assert!(!errors.is_empty() && errors.iter().all(|error| error.contains(&format!("/{reported}"))), "{missing}: {errors:?}");
    }
}

#[test]
fn a_process_without_user_ids_is_a_non_root_user() {
    let (fx, me) = fixture_of_self("procnouid");
    fx.write(&format!("/proc/{me}/status"), "Name:\tfixture\n");
    let mut info = ProcInfo::default();
    Process::new(me).fill_owner(&mut info).unwrap();
    assert_eq!(info.username, "<non-root>");
}
