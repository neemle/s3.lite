use std::collections::HashMap;
use std::collections::HashSet;
use crate::info::proc_info::Process;
use crate::info::proc_info::cpu_percent_of;
use crate::info::proc_info::create_time_of;
use crate::info::proc_info::memory_percent_of;
use crate::info::proc_info::page_size;
use crate::info::proc_info::parse_ids;
use crate::info::proc_info::stat_u64;
use crate::info::proc_info::status_name;
use crate::info::proc_info::times_of;
use crate::info::proc_info::user_name;

use crate::info::collectors::{Res, wire_io_err};
use crate::info::proc_info::{
    IOCountersStat, MemoryInfoStat, MemoryMapsStat, NumCtxSwitchesStat, PageFaultsStat,
    ProcTimesStat,
};
use crate::info::sys_config_procinfo::ProcInfo;
use super::sysroot::sys_path;
impl Process {
    fn new(pid: i32) -> Self {
        Process { pid }
    }

    fn path(&self, file: &str) -> String {
        sys_path(&format!("/proc/{}/{file}", self.pid))
    }

    fn read(&self, file: &str) -> Res<String> {
        let path = self.path(file);
        std::fs::read_to_string(&path).map_err(|error| wire_io_err("open", &path, &error))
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
        Ok(times_of(&self.stat()?))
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

    fn fill_identity(&self, info: &mut ProcInfo) -> Res<()> {
        let stat = self.stat()?;
        // Background: not the foreground process group of its terminal (pgrp != tpgid)
        info.is_background = stat_u64(&stat, 5) != stat_u64(&stat, 8);
        info.cpu_percent = cpu_percent_of(&stat);
        info.children_pi_ds = self.children();
        info.cmd_line = self.read("cmdline")?.split('\0').filter(|text| !text.is_empty()).collect::<Vec<_>>().join(" ");
        info.num_connections = self.num_connections() as i64;
        info.create_time = create_time_of(&stat);
        let cwd = self.path("cwd");
        info.cwd = std::fs::read_link(&cwd).map_err(|error| wire_io_err("readlink", &cwd, &error))?.to_string_lossy().to_string();
        let exe = self.path("exe");
        info.exec_path = std::fs::read_link(&exe).map_err(|error| wire_io_err("readlink", &exe, &error))?.to_string_lossy().to_string();
        Ok(())
    }

    fn fill_resources(&self, info: &mut ProcInfo) -> Res<()> {
        let state = self.status()?;
        info.gi_ds = parse_ids(state.get("Gid"));
        info.io_counters = self.io_counters()?;
        info.is_running = std::path::Path::new(&self.path("stat")).exists();
        info.mem_info = self.memory_info()?;
        info.mem_maps = self.memory_maps()?;
        info.mem_percent = memory_percent_of(info.mem_info.rss);
        info.name = state.get("Name").cloned().unwrap_or_default();
        Ok(())
    }

    fn fill_counters(&self, info: &mut ProcInfo) -> Res<()> {
        let state = self.status()?;
        let stat = self.stat()?;
        // Field 19 of /proc/<pid>/stat is the signed nice value.
        info.nice = stat.get(19 - 3).and_then(|value| value.parse().ok()).unwrap_or(0);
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
