//! Unit tests of the process collector against a fixture /proc.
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
    f[15] = "-5".into(); // 18 nice (kept as text)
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
    fx.write(&format!("{pid}/smaps_rollup"), "Rss: 10 kB\nPss: 9 kB\nSize: 20 kB\nSwap: 1 kB\nShared_Clean: 2 kB\nShared_Dirty: 3 kB\nPrivate_Clean: 4 kB\nPrivate_Dirty: 5 kB\nReferenced: 6 kB\nAnonymous: 7 kB\nVmFlags: rd ex\nnoise\n");
    fx.write(&format!("{pid}/cmdline"), "/usr/bin/fixture\0--flag\0value\0").mkdir(&format!("{pid}/fd"));
    fx.write("/etc/passwd", "root:x:0:0:root:/root:/bin/sh\nshort:line\nbob:x:1000:1000::/home/bob:/bin/sh\n");
    fx
}

#[test]
fn status_letters_map_to_names() {
    for (c, n) in [("R", "running"), ("S (sleeping)", "sleep"), ("D", "blocked"), ("T", "stop"), ("t", "stop"), ("Z", "zombie"), ("W", "wait"), ("I", "idle"), ("L", "lock"), ("X", ""), ("", "")] {
        assert_eq!(status_name(c), n, "{c}");
    }
}

#[test]
fn small_parsers() {
    assert_eq!(parse_ids(None), Vec::<i32>::new());
    assert_eq!(parse_ids(Some(&"1 2\t3 x".to_string())), vec![1, 2, 3]);
    assert_eq!(stat_u64(&["1".to_string()], 3), 1);
    assert_eq!(stat_u64(&[], 9), 0);
    assert_eq!(stat_u64(&["x".to_string()], 3), 0);
    let t = ProcTimesStat { user: 1.0, system: 2.0, idle: 3.0, nice: 4.0, iowait: 5.0, irq: 6.0, softirq: 7.0, steal: 8.0, ..Default::default() };
    assert_eq!(times_total(&t), 36.0);
    assert!(clock_ticks() > 0.0 && page_size() >= 4096);
}

#[test]
fn process_statistics_are_read_from_proc() {
    let fx = full_fixture("procstats");
    assert_eq!(proc_stat(PID).unwrap()[0], "S");
    assert!(proc_stat(1).unwrap_err().contains("/proc/1/stat"));
    fx.write("/proc/5/stat", "no paren here");
    assert_eq!(proc_stat(5).unwrap_err(), "invalid stat");
    assert_eq!(boot_time(), 1000);
    let t = proc_times(PID).unwrap();
    let hz = clock_ticks();
    assert_eq!((t.user, t.system, t.iowait), (200.0 / hz, 100.0 / hz, 50.0 / hz));
    assert_eq!(create_time(PID).unwrap(), ((10.0 / hz) as i64 + 1000) * 1000);
    assert!(cpu_percent(PID).unwrap() > 0.0);
    // a process "created in the future" has no meaningful rate
    fx.write(&format!("/proc/{PID}/stat"), &stat_line('S', 1, 7, 7, 9_999_999_999_999));
    assert_eq!(cpu_percent(PID).unwrap(), 0.0);
    assert!(cpu_percent(1).is_err());
}

#[test]
fn io_and_memory_counters() {
    let _fx = full_fixture("procio");
    let io = io_counters(PID).unwrap();
    assert_eq!((io.read_count, io.write_count, io.read_bytes, io.write_bytes), (1, 2, 3, 4));
    assert!(io_counters(1).is_err());
    let ps = page_size();
    let mi = memory_info(PID).unwrap();
    assert_eq!((mi.vms, mi.rss), (300 * ps, 100 * ps));
    assert!(memory_info(1).is_err());
}

#[test]
fn memory_maps_percent_and_status_files() {
    let _fx = full_fixture("procfiles");
    let ps = page_size();
    let maps = memory_maps(PID).unwrap();
    assert_eq!((maps[0].size, maps[0].rss, maps[0].pss, maps[0].swap, maps[0].shared_clean, maps[0].shared_dirty), (20, 10, 9, 1, 2, 3));
    assert_eq!((maps[0].private_clean, maps[0].private_dirty, maps[0].referenced, maps[0].anonymous), (4, 5, 6, 7));
    assert_eq!(mem_total(), 1024 * 1024);
    let pct = memory_percent(PID).unwrap();
    assert!((pct as f64 - 100.0 * (100 * ps) as f64 / (1024.0 * 1024.0)).abs() < 0.01);
    let state = status_map(PID).unwrap();
    assert_eq!((state["Name"].as_str(), state["Threads"].as_str()), ("fixture", "9"));
    assert!(status_map(1).is_err());
}

#[test]
fn smaps_is_the_fallback_of_the_rollup() {
    let fx = full_fixture("smaps");
    fx.remove(&format!("/proc/{PID}/smaps_rollup")).write(&format!("/proc/{PID}/smaps"), "Rss: 3 kB\n");
    assert_eq!(memory_maps(PID).unwrap()[0].rss, 3);
    fx.remove(&format!("/proc/{PID}/smaps"));
    assert!(memory_maps(PID).is_err());
}

#[test]
fn users_children_and_connections() {
    let fx = full_fixture("procrel");
    assert_eq!(user_name(0), "root");
    assert_eq!(user_name(1000), "bob");
    assert_eq!(user_name(31337), "<non-root>");
    fx.write("/proc/4300/stat", &stat_line('S', PID, 1, 1, 1)).write("/proc/4301/stat", &stat_line('S', PID, 1, 1, 1)).write("/proc/4302/stat", &stat_line('S', 1, 1, 1, 1));
    fx.write("/proc/notanumber/stat", "x");
    assert_eq!(children_of(PID), vec![4300, 4301]);
    assert_eq!(socket_inodes(PID).len(), 0);
    assert_eq!(num_connections(PID), 0);
}

#[test]
fn socket_links_count_as_connections() {
    let fx = full_fixture("procsock");
    let fd = fx.root.join(format!("proc/{PID}/fd"));
    std::os::unix::fs::symlink("socket:[555]", fd.join("3")).unwrap();
    std::os::unix::fs::symlink("/dev/null", fd.join("4")).unwrap();
    fx.write("/proc/net/tcp", "header\n 0: a b 0A c d e 1000 0 555 1\n 1: a b 0A c d e 1000 0 999 1\n 2: short\n");
    assert_eq!(socket_inodes(PID), std::collections::HashSet::from(["555".to_string()]));
    assert_eq!(num_connections(PID), 1);
}

#[test]
fn process_info_of_a_fixture_process() {
    let fx = full_fixture("procinfo");
    let root = fx.root.clone();
    std::os::unix::fs::symlink(root.join("cwd-target"), root.join(format!("proc/{PID}/cwd"))).unwrap();
    std::os::unix::fs::symlink("/usr/bin/fixture", root.join(format!("proc/{PID}/exe"))).unwrap();
    let mut p = ProcInfo::default();
    fill_proc_identity(PID, &mut p).unwrap();
    assert!(!p.is_background && p.cmd_line == "/usr/bin/fixture --flag value" && p.exec_path == "/usr/bin/fixture");
    assert!(p.cwd.ends_with("cwd-target") && p.create_time > 0 && p.num_connections == 0 && p.children_pi_ds.is_empty());
    fill_proc_resources(PID, &mut p).unwrap();
    assert_eq!((p.name.as_str(), p.gi_ds.clone(), p.is_running, p.io_counters.write_bytes), ("fixture", vec![100; 4], true, 4));
    fill_proc_counters(PID, &mut p).unwrap();
    assert_eq!((p.nice, p.num_threads, p.tgid, p.ppid, p.status.as_str(), p.num_f_ds), (0, 9, PID, 1, "sleep", 0));
    assert_eq!((p.num_ctx_switches.voluntary, p.num_ctx_switches.involuntary), (5, 6));
    assert_eq!((p.page_faults.minor_faults, p.page_faults.child_minor_faults, p.page_faults.major_faults, p.page_faults.child_major_faults), (11, 12, 13, 14));
    fill_proc_owner(PID, &mut p).unwrap();
    assert_eq!((p.ui_ds.clone(), p.username.as_str()), (vec![1000; 4], "bob"));
    assert!(p.times.user > 0.0);
    // foreground process group differs from the terminal's: background
    fx.write(&format!("/proc/{PID}/stat"), &stat_line('R', 1, 7, 8, 10));
    fill_proc_identity(PID, &mut p).unwrap();
    assert!(p.is_background);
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
