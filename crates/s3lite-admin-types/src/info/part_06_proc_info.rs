// madmin-go health.go GetProcInfo on top of gopsutil process (linux):
// /proc/<pid>/{stat,status,statm,io,smaps_rollup,fd}.
use super::*;
use super::sysroot::sys_path;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

type Res<T> = std::result::Result<T, String>;
use std::collections::HashSet;

/// cpu.TimesStat as gopsutil's process.Times fills it (user, system, iowait; the rest stays zero).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProcTimesStat {
    #[serde(rename = "cpu")]
    pub cpu: String,
    #[serde(rename = "user")]
    pub user: f64,
    #[serde(rename = "system")]
    pub system: f64,
    #[serde(rename = "idle")]
    pub idle: f64,
    #[serde(rename = "nice")]
    pub nice: f64,
    #[serde(rename = "iowait")]
    pub iowait: f64,
    #[serde(rename = "irq")]
    pub irq: f64,
    #[serde(rename = "softirq")]
    pub softirq: f64,
    #[serde(rename = "steal")]
    pub steal: f64,
    #[serde(rename = "guest")]
    pub guest: f64,
    #[serde(rename = "guestNice")]
    pub guest_nice: f64,
}

/// process.IOCountersStat
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct IOCountersStat {
    #[serde(rename = "readCount")]
    pub read_count: u64,
    #[serde(rename = "writeCount")]
    pub write_count: u64,
    #[serde(rename = "readBytes")]
    pub read_bytes: u64,
    #[serde(rename = "writeBytes")]
    pub write_bytes: u64,
}

/// process.MemoryInfoStat
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MemoryInfoStat {
    #[serde(rename = "rss")]
    pub rss: u64,
    #[serde(rename = "vms")]
    pub vms: u64,
    #[serde(rename = "hwm")]
    pub hwm: u64,
    #[serde(rename = "data")]
    pub data: u64,
    #[serde(rename = "stack")]
    pub stack: u64,
    #[serde(rename = "locked")]
    pub locked: u64,
    #[serde(rename = "swap")]
    pub swap: u64,
}

/// process.MemoryMapsStat
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MemoryMapsStat {
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "rss")]
    pub rss: u64,
    #[serde(rename = "size")]
    pub size: u64,
    #[serde(rename = "pss")]
    pub pss: u64,
    #[serde(rename = "sharedClean")]
    pub shared_clean: u64,
    #[serde(rename = "sharedDirty")]
    pub shared_dirty: u64,
    #[serde(rename = "privateClean")]
    pub private_clean: u64,
    #[serde(rename = "privateDirty")]
    pub private_dirty: u64,
    #[serde(rename = "referenced")]
    pub referenced: u64,
    #[serde(rename = "anonymous")]
    pub anonymous: u64,
    #[serde(rename = "swap")]
    pub swap: u64,
}

/// process.NumCtxSwitchesStat
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NumCtxSwitchesStat {
    #[serde(rename = "voluntary")]
    pub voluntary: i64,
    #[serde(rename = "involuntary")]
    pub involuntary: i64,
}

/// process.PageFaultsStat
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PageFaultsStat {
    #[serde(rename = "minorFaults")]
    pub minor_faults: u64,
    #[serde(rename = "majorFaults")]
    pub major_faults: u64,
    #[serde(rename = "childMinorFaults")]
    pub child_minor_faults: u64,
    #[serde(rename = "childMajorFaults")]
    pub child_major_faults: u64,
}

fn clock_ticks() -> f64 {
    let ticks = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    if ticks > 0 { ticks as f64 } else { 100.0 }
}

fn stat_u64(f: &[String], field: usize) -> u64 {
    f.get(field - 3).and_then(|value| value.parse().ok()).unwrap_or(0)
}

fn boot_time() -> u64 {
    let text = std::fs::read_to_string(sys_path("/proc/stat")).unwrap_or_default();
    text.lines().find_map(|line| line.strip_prefix("btime ")).and_then(|value| value.trim().parse().ok()).unwrap_or(0)
}

fn times_total(times: &ProcTimesStat) -> f64 {
    times.user + times.system + times.idle + times.nice + times.iowait + times.irq + times.softirq + times.steal
}

fn parse_ids(value: Option<&String>) -> Vec<i32> {
    value.map(|text| text.split_whitespace().filter_map(|x| x.parse().ok()).collect()).unwrap_or_default()
}

fn page_size() -> u64 {
    let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    if page_size > 0 { page_size as u64 } else { 4096 }
}

fn mem_total() -> u64 {
    let text = std::fs::read_to_string(sys_path("/proc/meminfo")).unwrap_or_default();
    let line = text.lines().find_map(|line| line.strip_prefix("MemTotal:"));
    let kb = line.and_then(|value| value.trim().trim_end_matches("kB").trim().parse::<u64>().ok());
    kb.unwrap_or(0) * 1024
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
    let passwd = std::fs::read_to_string(sys_path("/etc/passwd")).unwrap_or_default();
    for line in passwd.lines() {
        let f: Vec<&str> = line.split(':').collect();
        if f.len() > 2 && f[2].parse::<i32>().ok() == Some(uid) {
            return f[0].to_string();
        }
    }
    "<non-root>".to_string()
}

/// One process of /proc: the files of `/proc/<pid>` read and parsed (the root of /proc is `sys_path`).
struct Process {
    pid: i32,
}

impl Process {
    fn new(pid: i32) -> Self {
        Process { pid }
    }

    fn path(&self, file: &str) -> String {
        sys_path(&format!("/proc/{}/{file}", self.pid))
    }

    fn read(&self, file: &str) -> Res<String> {
        let path = self.path(file);
        std::fs::read_to_string(&path).map_err(|error| go_io_err("open", &path, &error))
    }

    /// /proc/<pid>/stat fields after `comm`: element i is field number i + 3 of proc(5) (state, ppid, pgrp, ...).
    fn stat(&self) -> Res<Vec<String>> {
        let text = self.read("stat")?;
        let rest = text.rfind(')').map(|i| &text[i + 1..]).ok_or("invalid stat")?;
        Ok(rest.split_whitespace().map(std::string::ToString::to_string).collect())
    }

    fn status(&self) -> Res<HashMap<String, String>> {
        let text = self.read("status")?;
        Ok(text.lines().filter_map(|line| line.split_once(':')).map(|(k, value)| (k.to_string(), value.trim().to_string())).collect())
    }

    fn times(&self) -> Res<ProcTimesStat> {
        let f = self.stat()?;
        let ct = clock_ticks();
        Ok(ProcTimesStat {
            cpu: "cpu".to_string(),
            user: stat_u64(&f, 14) as f64 / ct,
            system: stat_u64(&f, 15) as f64 / ct,
            iowait: stat_u64(&f, 42) as f64 / ct,
            ..Default::default()
        })
    }

    /// create time in milliseconds since the epoch, whole seconds like gopsutil.
    fn create_time(&self) -> Res<i64> {
        let f = self.stat()?;
        let secs = (stat_u64(&f, 22) as f64 / clock_ticks()) as u64 + boot_time();
        Ok(secs as i64 * 1000)
    }

    fn cpu_percent(&self) -> Res<f64> {
        let created_ms = self.create_time()?;
        let since_epoch = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        let now_ms = since_epoch.map(|duration| duration.as_millis() as i64).unwrap_or(0);
        let total = (now_ms - created_ms) as f64 / 1000.0;
        if total <= 0.0 {
            return Ok(0.0);
        }
        Ok(100.0 * times_total(&self.times()?) / total)
    }

    fn children(&self) -> Vec<i32> {
        let mut out: Vec<i32> = std::fs::read_dir(sys_path("/proc"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| entry.file_name().to_string_lossy().parse::<i32>().ok())
            .filter(|candidate| Process::new(*candidate).stat().is_ok_and(|f| stat_u64(&f, 4) as i32 == self.pid))
            .collect();
        out.sort();
        out
    }

    fn socket_inodes(&self) -> HashSet<String> {
        let mut set = HashSet::new();
        for entry in std::fs::read_dir(self.path("fd")).into_iter().flatten().flatten() {
            let link = std::fs::read_link(entry.path()).map(|target| target.to_string_lossy().to_string()).unwrap_or_default();
            if let Some(i) = link.strip_prefix("socket:[").and_then(|rest| rest.strip_suffix(']')) {
                set.insert(i.to_string());
            }
        }
        set
    }

    /// number of inet (tcp / udp, v4 / v6) connections that belong to the process.
    fn num_connections(&self) -> usize {
        let inodes = self.socket_inodes();
        let mut n = 0;
        for f in ["tcp", "tcp6", "udp", "udp6"] {
            let text = std::fs::read_to_string(sys_path(&format!("/proc/net/{f}"))).unwrap_or_default();
            n += text.lines().skip(1).filter(|line| line.split_whitespace().nth(9).is_some_and(|i| inodes.contains(i))).count();
        }
        n
    }

    fn io_counters(&self) -> Res<IOCountersStat> {
        let text = self.read("io")?;
        let mut io = IOCountersStat::default();
        for line in text.lines() {
            let Some((k, value)) = line.split_once(':') else { continue };
            let value: u64 = value.trim().parse().unwrap_or(0);
            match k {
                "syscr" => io.read_count = value,
                "syscw" => io.write_count = value,
                "read_bytes" => io.read_bytes = value,
                "write_bytes" => io.write_bytes = value,
                _ => {}
            }
        }
        Ok(io)
    }

    /// MemoryInfo from /proc/<pid>/statm: rss and vms only.
    fn memory_info(&self) -> Res<MemoryInfoStat> {
        let text = self.read("statm")?;
        let f: Vec<u64> = text.split(' ').take(2).map(|field| field.trim().parse().unwrap_or(0)).collect();
        let ps = page_size();
        Ok(MemoryInfoStat { vms: f[0] * ps, rss: f.get(1).copied().unwrap_or(0) * ps, ..Default::default() })
    }

    /// MemoryMaps(grouped = true): the sums of smaps_rollup (smaps when the rollup does not exist), in kB.
    fn memory_maps(&self) -> Res<Vec<MemoryMapsStat>> {
        let text = self.read("smaps_rollup").or_else(|_| self.read("smaps"))?;
        let mut maps = MemoryMapsStat::default();
        for line in text.lines().filter(|line| !line.contains("VmFlags")) {
            let Some((k, value)) = line.split_once(':') else { continue };
            let value: u64 = value.trim().trim_end_matches("kB").trim().parse().unwrap_or(0);
            match k {
                "Size" => maps.size += value,
                "Rss" => maps.rss += value,
                "Pss" => maps.pss += value,
                "Shared_Clean" => maps.shared_clean += value,
                "Shared_Dirty" => maps.shared_dirty += value,
                "Private_Clean" => maps.private_clean += value,
                "Private_Dirty" => maps.private_dirty += value,
                "Referenced" => maps.referenced += value,
                "Anonymous" => maps.anonymous += value,
                "Swap" => maps.swap += value,
                _ => {}
            }
        }
        Ok(vec![maps])
    }

    fn memory_percent(&self) -> Res<f32> {
        let rss = self.memory_info()?.rss;
        Ok((100.0 * rss as f64 / mem_total() as f64) as f32)
    }

    fn fill_identity(&self, info: &mut ProcInfo) -> Res<()> {
        let stat = self.stat()?;
        // Background: not the foreground process group of its terminal (pgrp != tpgid)
        info.is_background = stat_u64(&stat, 5) != stat_u64(&stat, 8);
        info.cpu_percent = self.cpu_percent()?;
        info.children_pi_ds = self.children();
        info.cmd_line = self.read("cmdline")?.split('\0').filter(|text| !text.is_empty()).collect::<Vec<_>>().join(" ");
        info.num_connections = self.num_connections() as i64;
        info.create_time = self.create_time()?;
        let cwd = self.path("cwd");
        info.cwd = std::fs::read_link(&cwd).map_err(|error| go_io_err("readlink", &cwd, &error))?.to_string_lossy().to_string();
        let exe = self.path("exe");
        info.exec_path = std::fs::read_link(&exe).map_err(|error| go_io_err("readlink", &exe, &error))?.to_string_lossy().to_string();
        Ok(())
    }

    fn fill_resources(&self, info: &mut ProcInfo) -> Res<()> {
        let state = self.status()?;
        info.gi_ds = parse_ids(state.get("Gid"));
        info.io_counters = self.io_counters()?;
        info.is_running = std::path::Path::new(&self.path("stat")).exists();
        info.mem_info = self.memory_info()?;
        info.mem_maps = self.memory_maps()?;
        info.mem_percent = self.memory_percent()?;
        info.name = state.get("Name").cloned().unwrap_or_default();
        Ok(())
    }

    fn fill_counters(&self, info: &mut ProcInfo) -> Res<()> {
        let state = self.status()?;
        let stat = self.stat()?;
        info.nice = stat_u64(&stat, 18) as i32;
        info.num_ctx_switches = NumCtxSwitchesStat {
            voluntary: state.get("voluntary_ctxt_switches").and_then(|value| value.parse().ok()).unwrap_or(0),
            involuntary: state.get("nonvoluntary_ctxt_switches").and_then(|value| value.parse().ok()).unwrap_or(0),
        };
        info.num_f_ds = std::fs::read_dir(self.path("fd")).map(|directory| directory.count() as i32).unwrap_or(0);
        info.num_threads = state.get("Threads").and_then(|value| value.parse().ok()).unwrap_or(0);
        info.page_faults = PageFaultsStat {
            minor_faults: stat_u64(&stat, 10),
            major_faults: stat_u64(&stat, 12),
            child_minor_faults: stat_u64(&stat, 11),
            child_major_faults: stat_u64(&stat, 13),
        };
        info.ppid = stat_u64(&stat, 4) as i32;
        info.status = status_name(state.get("State").map(std::string::String::as_str).unwrap_or(""));
        info.tgid = state.get("Tgid").and_then(|value| value.parse().ok()).unwrap_or(0);
        Ok(())
    }

    fn fill_owner(&self, info: &mut ProcInfo) -> Res<()> {
        info.times = self.times()?;
        let state = self.status()?;
        info.ui_ds = parse_ids(state.get("Uid"));
        // in some environments the user name cannot be found: not an error
        info.username = info.ui_ds.first().map(|uid| user_name(*uid)).unwrap_or_else(|| "<non-root>".to_string());
        Ok(())
    }
}

/// GetProcInfo returns current s3.lite process information.
pub async fn get_proc_info<C: ?Sized>(_ctx: &C, address: &str) -> ProcInfo {
    proc_info(address)
}

fn proc_info(address: &str) -> ProcInfo {
    let process = Process::new(std::process::id() as i32);
    let mut info = ProcInfo::default();
    info.node_common.addr = address.to_string();
    info.pid = process.pid;
    let steps: [fn(&Process, &mut ProcInfo) -> Res<()>; 4] = [Process::fill_identity, Process::fill_resources, Process::fill_counters, Process::fill_owner];
    for step in steps {
        if let Err(error) = step(&process, &mut info) {
            info.node_common.error = error;
            return info;
        }
    }
    info
}

#[cfg(test)]
#[path = "proc_tests.rs"]
mod tests;
