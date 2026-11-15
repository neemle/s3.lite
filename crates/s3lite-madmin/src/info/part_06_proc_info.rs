// madmin-go health.go GetProcInfo on top of gopsutil process (linux):
// /proc/<pid>/{stat,status,statm,io,smaps_rollup,fd}.
use super::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

type Res<T> = std::result::Result<T, String>;
use std::collections::HashSet;

/// cpu.TimesStat as gopsutil's process.Times fills it (user, system, iowait; the rest stays zero).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProcTimesStat {
    #[serde(rename = "cpu")]
    pub CPU: String,
    #[serde(rename = "user")]
    pub User: f64,
    #[serde(rename = "system")]
    pub System: f64,
    #[serde(rename = "idle")]
    pub Idle: f64,
    #[serde(rename = "nice")]
    pub Nice: f64,
    #[serde(rename = "iowait")]
    pub Iowait: f64,
    #[serde(rename = "irq")]
    pub Irq: f64,
    #[serde(rename = "softirq")]
    pub Softirq: f64,
    #[serde(rename = "steal")]
    pub Steal: f64,
    #[serde(rename = "guest")]
    pub Guest: f64,
    #[serde(rename = "guestNice")]
    pub GuestNice: f64,
}

/// process.IOCountersStat
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct IOCountersStat {
    #[serde(rename = "readCount")]
    pub ReadCount: u64,
    #[serde(rename = "writeCount")]
    pub WriteCount: u64,
    #[serde(rename = "readBytes")]
    pub ReadBytes: u64,
    #[serde(rename = "writeBytes")]
    pub WriteBytes: u64,
}

/// process.MemoryInfoStat
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MemoryInfoStat {
    #[serde(rename = "rss")]
    pub RSS: u64,
    #[serde(rename = "vms")]
    pub VMS: u64,
    #[serde(rename = "hwm")]
    pub HWM: u64,
    #[serde(rename = "data")]
    pub Data: u64,
    #[serde(rename = "stack")]
    pub Stack: u64,
    #[serde(rename = "locked")]
    pub Locked: u64,
    #[serde(rename = "swap")]
    pub Swap: u64,
}

/// process.MemoryMapsStat
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MemoryMapsStat {
    #[serde(rename = "path")]
    pub Path: String,
    #[serde(rename = "rss")]
    pub Rss: u64,
    #[serde(rename = "size")]
    pub Size: u64,
    #[serde(rename = "pss")]
    pub Pss: u64,
    #[serde(rename = "sharedClean")]
    pub SharedClean: u64,
    #[serde(rename = "sharedDirty")]
    pub SharedDirty: u64,
    #[serde(rename = "privateClean")]
    pub PrivateClean: u64,
    #[serde(rename = "privateDirty")]
    pub PrivateDirty: u64,
    #[serde(rename = "referenced")]
    pub Referenced: u64,
    #[serde(rename = "anonymous")]
    pub Anonymous: u64,
    #[serde(rename = "swap")]
    pub Swap: u64,
}

/// process.NumCtxSwitchesStat
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NumCtxSwitchesStat {
    #[serde(rename = "voluntary")]
    pub Voluntary: i64,
    #[serde(rename = "involuntary")]
    pub Involuntary: i64,
}

/// process.PageFaultsStat
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PageFaultsStat {
    #[serde(rename = "minorFaults")]
    pub MinorFaults: u64,
    #[serde(rename = "majorFaults")]
    pub MajorFaults: u64,
    #[serde(rename = "childMinorFaults")]
    pub ChildMinorFaults: u64,
    #[serde(rename = "childMajorFaults")]
    pub ChildMajorFaults: u64,
}

fn proc_path(pid: i32, file: &str) -> String {
    format!("/proc/{}/{}", pid, file)
}

fn read_proc(pid: i32, file: &str) -> Res<String> {
    let p = proc_path(pid, file);
    std::fs::read_to_string(&p).map_err(|e| go_io_err("open", &p, &e))
}

fn clock_ticks() -> f64 {
    let t = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    if t > 0 { t as f64 } else { 100.0 }
}

/// /proc/<pid>/stat fields after `comm`: element i is field number i + 3 of proc(5) (state, ppid, pgrp, ...).
fn proc_stat(pid: i32) -> Res<Vec<String>> {
    let t = read_proc(pid, "stat")?;
    let rest = t.rfind(')').map(|i| &t[i + 1..]).ok_or("invalid stat")?;
    Ok(rest.split_whitespace().map(|s| s.to_string()).collect())
}

fn stat_u64(f: &[String], field: usize) -> u64 {
    f.get(field - 3).and_then(|v| v.parse().ok()).unwrap_or(0)
}

fn status_map(pid: i32) -> Res<HashMap<String, String>> {
    let t = read_proc(pid, "status")?;
    Ok(t.lines().filter_map(|l| l.split_once(':')).map(|(k, v)| (k.to_string(), v.trim().to_string())).collect())
}

fn boot_time() -> u64 {
    let t = std::fs::read_to_string("/proc/stat").unwrap_or_default();
    t.lines().find_map(|l| l.strip_prefix("btime ")).and_then(|v| v.trim().parse().ok()).unwrap_or(0)
}

fn proc_times(pid: i32) -> Res<ProcTimesStat> {
    let f = proc_stat(pid)?;
    let ct = clock_ticks();
    Ok(ProcTimesStat {
        CPU: "cpu".to_string(),
        User: stat_u64(&f, 14) as f64 / ct,
        System: stat_u64(&f, 15) as f64 / ct,
        Iowait: stat_u64(&f, 42) as f64 / ct,
        ..Default::default()
    })
}

fn times_total(t: &ProcTimesStat) -> f64 {
    t.User + t.System + t.Idle + t.Nice + t.Iowait + t.Irq + t.Softirq + t.Steal
}

/// create time in milliseconds since the epoch, whole seconds like gopsutil.
fn create_time(pid: i32) -> Res<i64> {
    let f = proc_stat(pid)?;
    let secs = (stat_u64(&f, 22) as f64 / clock_ticks()) as u64 + boot_time();
    Ok(secs as i64 * 1000)
}

fn cpu_percent(pid: i32) -> Res<f64> {
    let created_ms = create_time(pid)?;
    let since_epoch = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let now_ms = since_epoch.map(|d| d.as_millis() as i64).unwrap_or(0);
    let total = (now_ms - created_ms) as f64 / 1000.0;
    if total <= 0.0 {
        return Ok(0.0);
    }
    Ok(100.0 * times_total(&proc_times(pid)?) / total)
}

fn children_of(pid: i32) -> Vec<i32> {
    let mut out: Vec<i32> = std::fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_string_lossy().parse::<i32>().ok())
        .filter(|c| proc_stat(*c).map_or(false, |f| stat_u64(&f, 4) as i32 == pid))
        .collect();
    out.sort();
    out
}

fn socket_inodes(pid: i32) -> HashSet<String> {
    let mut set = HashSet::new();
    for e in std::fs::read_dir(proc_path(pid, "fd")).into_iter().flatten().flatten() {
        let link = std::fs::read_link(e.path()).map(|l| l.to_string_lossy().to_string()).unwrap_or_default();
        if let Some(i) = link.strip_prefix("socket:[").and_then(|s| s.strip_suffix(']')) {
            set.insert(i.to_string());
        }
    }
    set
}

/// number of inet (tcp / udp, v4 / v6) connections that belong to the process.
fn num_connections(pid: i32) -> usize {
    let inodes = socket_inodes(pid);
    let mut n = 0;
    for f in ["tcp", "tcp6", "udp", "udp6"] {
        let t = std::fs::read_to_string(format!("/proc/net/{}", f)).unwrap_or_default();
        n += t.lines().skip(1).filter(|l| l.split_whitespace().nth(9).map_or(false, |i| inodes.contains(i))).count();
    }
    n
}

fn parse_ids(v: Option<&String>) -> Vec<i32> {
    v.map(|s| s.split_whitespace().filter_map(|x| x.parse().ok()).collect()).unwrap_or_default()
}

fn io_counters(pid: i32) -> Res<IOCountersStat> {
    let t = read_proc(pid, "io")?;
    let mut io = IOCountersStat::default();
    for l in t.lines() {
        let Some((k, v)) = l.split_once(':') else { continue };
        let v: u64 = v.trim().parse().unwrap_or(0);
        match k {
            "syscr" => io.ReadCount = v,
            "syscw" => io.WriteCount = v,
            "read_bytes" => io.ReadBytes = v,
            "write_bytes" => io.WriteBytes = v,
            _ => {}
        }
    }
    Ok(io)
}

fn page_size() -> u64 {
    let p = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    if p > 0 { p as u64 } else { 4096 }
}

/// MemoryInfo from /proc/<pid>/statm: rss and vms only.
fn memory_info(pid: i32) -> Res<MemoryInfoStat> {
    let t = read_proc(pid, "statm")?;
    let f: Vec<u64> = t.split(' ').take(2).map(|s| s.trim().parse().unwrap_or(0)).collect();
    let ps = page_size();
    Ok(MemoryInfoStat { VMS: f[0] * ps, RSS: f.get(1).copied().unwrap_or(0) * ps, ..Default::default() })
}

/// MemoryMaps(grouped = true): the sums of smaps_rollup (smaps when the rollup does not exist), in kB.
fn memory_maps(pid: i32) -> Res<Vec<MemoryMapsStat>> {
    let t = read_proc(pid, "smaps_rollup").or_else(|_| read_proc(pid, "smaps"))?;
    let mut m = MemoryMapsStat::default();
    for l in t.lines().filter(|l| !l.contains("VmFlags")) {
        let Some((k, v)) = l.split_once(':') else { continue };
        let v: u64 = v.trim().trim_end_matches("kB").trim().parse().unwrap_or(0);
        match k {
            "Size" => m.Size += v,
            "Rss" => m.Rss += v,
            "Pss" => m.Pss += v,
            "Shared_Clean" => m.SharedClean += v,
            "Shared_Dirty" => m.SharedDirty += v,
            "Private_Clean" => m.PrivateClean += v,
            "Private_Dirty" => m.PrivateDirty += v,
            "Referenced" => m.Referenced += v,
            "Anonymous" => m.Anonymous += v,
            "Swap" => m.Swap += v,
            _ => {}
        }
    }
    Ok(vec![m])
}

fn mem_total() -> u64 {
    let t = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let line = t.lines().find_map(|l| l.strip_prefix("MemTotal:"));
    let kb = line.and_then(|v| v.trim().trim_end_matches("kB").trim().parse::<u64>().ok());
    kb.unwrap_or(0) * 1024
}

fn memory_percent(pid: i32) -> Res<f32> {
    let rss = memory_info(pid)?.RSS;
    Ok((100.0 * rss as f64 / mem_total() as f64) as f32)
}

/// gopsutil convertStatusChar
fn status_name(state: &str) -> String {
    match state.chars().next() {
        Some('R') => "running",
        Some('S') => "sleep",
        Some('D') => "blocked",
        Some('T') | Some('t') => "stop",
        Some('Z') => "zombie",
        Some('W') => "wait",
        Some('I') => "idle",
        Some('L') => "lock",
        _ => "",
    }
    .to_string()
}

fn user_name(uid: i32) -> String {
    let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
    for l in passwd.lines() {
        let f: Vec<&str> = l.split(':').collect();
        if f.len() > 2 && f[2].parse::<i32>().ok() == Some(uid) {
            return f[0].to_string();
        }
    }
    "<non-root>".to_string()
}

fn fill_proc_identity(pid: i32, p: &mut ProcInfo) -> Res<()> {
    let stat = proc_stat(pid)?;
    // Background: not the foreground process group of its terminal (pgrp != tpgid)
    p.IsBackground = stat_u64(&stat, 5) != stat_u64(&stat, 8);
    p.CPUPercent = cpu_percent(pid)?;
    p.ChildrenPIDs = children_of(pid);
    p.CmdLine = read_proc(pid, "cmdline")?.split('\0').filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
    p.NumConnections = num_connections(pid) as i64;
    p.CreateTime = create_time(pid)?;
    let cwd = proc_path(pid, "cwd");
    p.Cwd = std::fs::read_link(&cwd).map_err(|e| go_io_err("readlink", &cwd, &e))?.to_string_lossy().to_string();
    let exe = proc_path(pid, "exe");
    p.ExecPath = std::fs::read_link(&exe).map_err(|e| go_io_err("readlink", &exe, &e))?.to_string_lossy().to_string();
    Ok(())
}

fn fill_proc_resources(pid: i32, p: &mut ProcInfo) -> Res<()> {
    let st = status_map(pid)?;
    p.GIDs = parse_ids(st.get("Gid"));
    p.IOCounters = io_counters(pid)?;
    p.IsRunning = std::path::Path::new(&proc_path(pid, "stat")).exists();
    p.MemInfo = memory_info(pid)?;
    p.MemMaps = memory_maps(pid)?;
    p.MemPercent = memory_percent(pid)?;
    p.Name = st.get("Name").cloned().unwrap_or_default();
    Ok(())
}

fn fill_proc_counters(pid: i32, p: &mut ProcInfo) -> Res<()> {
    let st = status_map(pid)?;
    let stat = proc_stat(pid)?;
    p.Nice = stat_u64(&stat, 18) as i32;
    p.NumCtxSwitches = NumCtxSwitchesStat {
        Voluntary: st.get("voluntary_ctxt_switches").and_then(|v| v.parse().ok()).unwrap_or(0),
        Involuntary: st.get("nonvoluntary_ctxt_switches").and_then(|v| v.parse().ok()).unwrap_or(0),
    };
    p.NumFDs = std::fs::read_dir(proc_path(pid, "fd")).map(|d| d.count() as i32).unwrap_or(0);
    p.NumThreads = st.get("Threads").and_then(|v| v.parse().ok()).unwrap_or(0);
    p.PageFaults = PageFaultsStat {
        MinorFaults: stat_u64(&stat, 10),
        MajorFaults: stat_u64(&stat, 12),
        ChildMinorFaults: stat_u64(&stat, 11),
        ChildMajorFaults: stat_u64(&stat, 13),
    };
    p.PPID = stat_u64(&stat, 4) as i32;
    p.Status = status_name(st.get("State").map(|s| s.as_str()).unwrap_or(""));
    p.TGID = st.get("Tgid").and_then(|v| v.parse().ok()).unwrap_or(0);
    Ok(())
}

fn fill_proc_owner(pid: i32, p: &mut ProcInfo) -> Res<()> {
    p.Times = proc_times(pid)?;
    let st = status_map(pid)?;
    p.UIDs = parse_ids(st.get("Uid"));
    // in some environments the user name cannot be found: not an error
    p.Username = p.UIDs.first().map(|u| user_name(*u)).unwrap_or_else(|| "<non-root>".to_string());
    Ok(())
}

/// GetProcInfo returns current s3.lite process information.
pub async fn GetProcInfo<C: ?Sized>(ctx: &C, addr: &str) -> ProcInfo {
    let pid = std::process::id() as i32;
    let mut p = ProcInfo::default();
    p.NodeCommon.Addr = addr.to_string();
    p.PID = pid;
    let steps: [fn(i32, &mut ProcInfo) -> Res<()>; 4] =
        [fill_proc_identity, fill_proc_resources, fill_proc_counters, fill_proc_owner];
    for step in steps {
        if let Err(e) = step(pid, &mut p) {
            p.NodeCommon.Error = e;
            return p;
        }
    }
    p
}
