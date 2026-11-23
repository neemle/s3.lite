use crate::cmd::TeleState;
use s3lite_admin_types as admin_types;
use crate::cmd::{
    CPU_IDLE, CPU_IO_WAIT, CPU_SUBSYSTEM,
    INTERFACE_SUBSYSTEM, MEM_AVAILABLE, MEM_BUFFERS, MEM_CACHE, MEM_FREE, MEM_SHARED,
    MEM_SUBSYSTEM, MEM_USED, MEM_USED_PERC, TOTAL_METRIC,
};
use std::collections::HashMap;
use std::borrow::Cow;
use crate::metrics_resource::constants::{CPU_LOAD1, CPU_LOAD15, CPU_LOAD15_PERC, CPU_LOAD1_PERC, CPU_LOAD5, CPU_LOAD5_PERC, CPU_NICE, CPU_STEAL, CPU_SYSTEM, CPU_USER, INTERFACE_RX_BYTES, INTERFACE_RX_ERRORS, INTERFACE_TX_BYTES, INTERFACE_TX_ERRORS};
use crate::metrics_resource::resource_metrics::update_resource_metrics;

/// Feeds the resource metrics of this node from a realtime report.
pub(super) struct ResourceUpdater<'a> {
    pub(super) tele: &'a TeleState,
}

impl ResourceUpdater<'_> {
pub(super) fn net(&self, net: &admin_types::NetMetrics) {
        let stats = &net.net_stats;
        if stats.name.is_empty() {
            return;
        }
        let labels: HashMap<String, String> = HashMap::from([("interface".to_string(), stats.name.clone())]);
        update_resource_metrics(self.tele, (INTERFACE_SUBSYSTEM, INTERFACE_RX_BYTES), stats.rx_bytes as f64, &labels, true);
        update_resource_metrics(self.tele, (INTERFACE_SUBSYSTEM, INTERFACE_RX_ERRORS), stats.rx_errors as f64, &labels, true);
        update_resource_metrics(self.tele, (INTERFACE_SUBSYSTEM, INTERFACE_TX_BYTES), stats.tx_bytes as f64, &labels, true);
        update_resource_metrics(self.tele, (INTERFACE_SUBSYSTEM, INTERFACE_TX_ERRORS), stats.tx_errors as f64, &labels, true);
    }

pub(super) fn mem(&self, mem: &admin_types::MemMetrics) {
        let stats = &mem.info;
        if stats.node_common.addr.is_empty() {
            return;
        }
        let labels: HashMap<String, String> = HashMap::new();
        let used_percent = (stats.used.wrapping_mul(100).wrapping_mul(100) as f64 / stats.total as f64).round() / 100.0;
        let samples = [
            (TOTAL_METRIC, stats.total as f64),
            (Cow::Borrowed(MEM_USED), stats.used as f64),
            (Cow::Borrowed(MEM_USED_PERC), used_percent),
            (Cow::Borrowed(MEM_FREE), stats.free as f64),
            (Cow::Borrowed(MEM_SHARED), stats.shared as f64),
            (Cow::Borrowed(MEM_BUFFERS), stats.buffers as f64),
            (Cow::Borrowed(MEM_AVAILABLE), stats.available as f64),
            (Cow::Borrowed(MEM_CACHE), stats.cache as f64),
        ];
        for (name, value) in samples {
            update_resource_metrics(self.tele, (MEM_SUBSYSTEM, name), value, &labels, false);
        }
    }

pub(super) fn cpu(&self, cpu: &admin_types::CPUMetrics) {
        let labels: HashMap<String, String> = HashMap::new();
        let percent = |part: f64, total: f64| (part / total * 100.0 * 100.0).round() / 100.0;
        if let Some(times) = &cpu.times_stat {
            let total = times.user + times.system + times.idle + times.iowait + times.nice + times.steal;
            let samples = [(CPU_USER, times.user), (CPU_SYSTEM, times.system), (CPU_IDLE, times.idle), (CPU_IO_WAIT, times.iowait), (CPU_NICE, times.nice), (CPU_STEAL, times.steal)];
            for (name, time) in samples {
                update_resource_metrics(self.tele, (CPU_SUBSYSTEM, name), percent(time, total), &labels, false);
            }
        }
        let Some(load) = &cpu.load_stat else { return };
        update_resource_metrics(self.tele, (CPU_SUBSYSTEM, CPU_LOAD1), load.load1, &labels, false);
        update_resource_metrics(self.tele, (CPU_SUBSYSTEM, CPU_LOAD5), load.load5, &labels, false);
        update_resource_metrics(self.tele, (CPU_SUBSYSTEM, CPU_LOAD15), load.load15, &labels, false);
        if cpu.cpu_count > 0 {
            let cpu_count = cpu.cpu_count as f64;
            let samples = [(CPU_LOAD1_PERC, load.load1), (CPU_LOAD5_PERC, load.load5), (CPU_LOAD15_PERC, load.load15)];
            for (name, load_average) in samples {
                update_resource_metrics(self.tele, (CPU_SUBSYSTEM, name), (load_average * 100.0 * 100.0 / cpu_count).round() / 100.0, &labels, false);
            }
        }
    }
}
