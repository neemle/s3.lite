use crate::*;
use s3lite_time::Timestamp;
use serde_json::json;
use std::time::{Duration, UNIX_EPOCH};

fn sample(collected: Timestamp, factor: u64) -> Metrics {
    let disk = DiskMetric {
        collected_at: collected,
        n_disks: 1,
        life_time_ops: [("read".into(), 20 * factor)].into(),
        io_stats: DiskIOStats {
            read_i_os: 15 * factor,
            write_sectors: 8 * factor,
            ..Default::default()
        },
        ..Default::default()
    };
    let stat = TimedAction {
        count: factor,
        acc_time: 30 * factor,
        min_time: 15 / factor,
        max_time: 30 + factor,
        bytes: 4096 * factor,
    };
    Metrics {
        disk: Some(disk),
        os: Some(OSMetrics {
            collected_at: collected,
            life_time_ops: Some([("open".into(), 7 * factor)].into()),
            last_minute: OSMetricsLastMinute {
                operations: Some([("open".into(), stat)].into()),
            },
        }),
        net: Some(NetMetrics {
            collected_at: collected,
            interface_name: "eth0".into(),
            net_stats: NetDevLine {
                name: "eth0".into(),
                rx_bytes: 2048 * factor,
                tx_packets: 30 * factor,
                ..Default::default()
            },
        }),
        mem: Some(MemMetrics {
            collected_at: collected,
            info: MemInfo {
                total: 8 * 1024 * factor,
                used: 4 * 1024 * factor,
                available: 4 * 1024 * factor,
                ..Default::default()
            },
        }),
        cpu: Some(CPUMetrics {
            collected_at: collected,
            times_stat: Some(TimesStat {
                user: 2.0 * factor as f64,
                idle: 5.0 * factor as f64,
                ..Default::default()
            }),
            load_stat: Some(AvgStat {
                load1: factor as f64,
                load5: factor as f64,
                load15: factor as f64,
            }),
            cpu_count: 2,
        }),
        runtime: Some(RuntimeMetrics {
            uint_metrics: [("/gc/cycles/total:gc-cycles".into(), 4 * factor)].into(),
            float_metrics: [("/cpu/classes/total:cpu-seconds".into(), 15.0 * factor as f64)].into(),
            n: 1,
            ..Default::default()
        }),
        ..Default::default()
    }
}

mod peer_cluster_tests;
mod operation_metrics_tests;
