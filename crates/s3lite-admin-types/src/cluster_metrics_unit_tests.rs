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

#[test]
fn cluster_metrics_keep_per_host_details_and_aggregate_two_nodes() {
    let early = Timestamp::from(UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    let late = Timestamp::from(UNIX_EPOCH + Duration::from_secs(1_700_000_020));
    let first = sample(early, 1);
    let second = sample(late, 2);
    let mut cluster = RealtimeMetrics::default();
    cluster.merge(&RealtimeMetrics {
        hosts: vec!["node-b".into()],
        by_host: [("node-b".into(), first.clone())].into(),
        by_disk: [("node-b:/archive".into(), first.disk.clone().unwrap())].into(),
        aggregated: first,
        ..Default::default()
    });
    cluster.merge(&RealtimeMetrics {
        hosts: vec!["node-a".into()],
        by_host: [("node-a".into(), second.clone())].into(),
        by_disk: [("node-a:/archive".into(), second.disk.clone().unwrap())].into(),
        aggregated: second,
        final_: true,
        ..Default::default()
    });
    cluster.merge(&RealtimeMetrics::default());
    assert_eq!(cluster.hosts, ["node-b", "node-a"]);
    assert!(cluster.final_);
    assert_eq!(cluster.by_disk.len(), 2);

    let data = &cluster.aggregated;
    let disk = data.disk.as_ref().unwrap();
    assert_eq!((disk.collected_at, disk.n_disks), (late, 2));
    assert_eq!((disk.io_stats.read_i_os, disk.io_stats.write_sectors), (45, 24));
    assert_eq!(disk.life_time_ops["read"], 60);
    let net = data.net.as_ref().unwrap();
    assert_eq!(
        (net.collected_at, net.net_stats.rx_bytes, net.net_stats.tx_packets),
        (late, 6144, 90)
    );
    assert!(net.interface_name.is_empty() && net.net_stats.name.is_empty());
    assert_eq!(cluster.by_host["node-a"].net.as_ref().unwrap().interface_name, "eth0");
    let mem = data.mem.as_ref().unwrap();
    assert_eq!((mem.info.total, mem.info.available), (24 * 1024, 12 * 1024));
    let cpu = data.cpu.as_ref().unwrap();
    assert_eq!(
        (
            cpu.cpu_count,
            cpu.times_stat.as_ref().unwrap().idle,
            cpu.load_stat.as_ref().unwrap().load1
        ),
        (4, 15.0, 3.0)
    );
    let runtime = data.runtime.as_ref().unwrap();
    assert_eq!(runtime.uint_metrics["/gc/cycles/total:gc-cycles"], 12);
    assert_eq!(runtime.float_metrics["/cpu/classes/total:cpu-seconds"], 45.0);
    let os = data.os.as_ref().unwrap();
    assert_eq!(os.life_time_ops.as_ref().unwrap()["open"], 21);
    assert_eq!(
        os.last_minute.operations.as_ref().unwrap()["open"],
        TimedAction {
            count: 3,
            acc_time: 90,
            min_time: 7,
            max_time: 32,
            bytes: 12288
        }
    );

    let wire = serde_json::to_string(&cluster).unwrap();
    assert!(wire.contains(r#""by_host":{"node-a":"#));
    assert!(wire.contains(r#""by_disk":{"node-a:/archive":"#));
    let decoded: RealtimeMetrics = serde_json::from_str(&wire).unwrap();
    assert_eq!(decoded.by_disk, cluster.by_disk);
}

#[test]
fn delayed_peer_collection_adds_counters_without_replacing_the_newer_sample_time() {
    let early = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let late = Timestamp::from_secs_nanos(1_700_000_020, 0);
    let mut current = sample(late, 2);
    let mut delayed = sample(early, 1);
    let delayed_os = delayed.os.as_mut().unwrap();
    delayed_os.life_time_ops = None;
    delayed_os.last_minute.operations = None;
    let delayed_cpu = delayed.cpu.as_mut().unwrap();
    delayed_cpu.times_stat = None;
    delayed_cpu.load_stat = None;

    let mut cluster = RealtimeMetrics {
        by_disk: [("node-a:/archive".into(), current.disk.clone().unwrap())].into(),
        ..Default::default()
    };
    cluster.merge(&RealtimeMetrics {
        by_disk: [("node-a:/archive".into(), delayed.disk.clone().unwrap())].into(),
        ..Default::default()
    });
    assert_eq!(cluster.by_disk["node-a:/archive"].collected_at, late);
    assert_eq!(cluster.by_disk["node-a:/archive"].life_time_ops["read"], 60);

    current.merge(&delayed);
    assert_eq!(current.disk.unwrap().collected_at, late);
    assert_eq!(current.net.unwrap().collected_at, late);
    assert_eq!(current.mem.unwrap().collected_at, late);
    let os = current.os.unwrap();
    assert_eq!(os.collected_at, late);
    assert_eq!(os.life_time_ops.unwrap()["open"], 14);
    assert_eq!(os.last_minute.operations.unwrap()["open"].count, 2);

    let cpu = current.cpu.unwrap();
    assert_eq!((cpu.collected_at, cpu.cpu_count), (late, 4));
    let mut aggregate = CPUMetrics::default();
    aggregate.merge(&cpu);
    assert_eq!(aggregate.times_stat.unwrap().idle, 10.0);
    assert_eq!(aggregate.load_stat.unwrap().load1, 2.0);
}

#[test]
fn a_peer_with_no_new_operations_leaves_last_minute_latency_extremes_intact() {
    let mut disk = DiskMetric::default();
    let observed = TimedAction {
        count: 2,
        acc_time: 24,
        min_time: 9,
        max_time: 15,
        bytes: 8192,
    };
    let report = |operation| DiskMetric {
        last_minute: DiskMetricLastMinute {
            operations: [("read".into(), operation)].into(),
        },
        ..Default::default()
    };
    disk.merge(&report(observed.clone()));
    disk.merge(&report(TimedAction::default()));
    let steady = TimedAction {
        count: 1,
        acc_time: 12,
        min_time: 12,
        max_time: 12,
        bytes: 4096,
    };
    disk.merge(&report(steady));
    assert_eq!(
        disk.last_minute.operations["read"],
        TimedAction {
            count: 3,
            acc_time: 36,
            min_time: 9,
            max_time: 15,
            bytes: 12288,
        }
    );
}

#[test]
fn rpc_merging_sums_peer_routes_and_keeps_the_latest_timings() {
    let early = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    let late = early + Duration::from_secs(10);
    let mut total = RPCMetrics::default();
    let first = RPCMetrics {
        collected_at: early,
        connected: 2,
        last_connect_time: early,
        last_pong_time: early,
        last_ping_ms: 25.0,
        max_ping_dur_ms: 38.0,
        by_destination: [(
            "node-a".into(),
            RPCMetrics {
                outgoing_messages: 10,
                ..Default::default()
            },
        )]
        .into(),
        by_caller: [(
            "node-b".into(),
            RPCMetrics {
                incoming_messages: 3,
                ..Default::default()
            },
        )]
        .into(),
        ..Default::default()
    };
    let second = RPCMetrics {
        collected_at: late,
        connected: 3,
        last_connect_time: late,
        last_pong_time: late,
        last_ping_ms: 14.0,
        max_ping_dur_ms: 17.0,
        by_destination: [(
            "node-a".into(),
            RPCMetrics {
                outgoing_messages: 9,
                ..Default::default()
            },
        )]
        .into(),
        by_caller: [(
            "node-b".into(),
            RPCMetrics {
                incoming_messages: 6,
                ..Default::default()
            },
        )]
        .into(),
        ..Default::default()
    };
    total.merge(&first);
    total.merge(&second);
    total.merge(&RPCMetrics::default());
    assert_eq!(
        (total.collected_at, total.last_connect_time, total.last_pong_time),
        (late, late, late)
    );
    assert_eq!(
        (total.connected, total.last_ping_ms, total.max_ping_dur_ms),
        (5, 14.0, 38.0)
    );
    assert_eq!(total.by_destination["node-a"].outgoing_messages, 19);
    assert_eq!(total.by_caller["node-b"].incoming_messages, 9);
    let response = serde_json::to_value(&total).unwrap();
    assert_eq!(response["byCaller"]["node-b"]["lastPongTime"], "0001-01-01T00:00:00Z");
    let decoded: RPCMetrics = serde_json::from_value(response).unwrap();
    assert_eq!(decoded.last_pong_time, late);
    assert_eq!(decoded.by_destination["node-a"].outgoing_messages, 19);
    let invalid = json!({"lastPongTime": "yesterday"});
    assert!(serde_json::from_value::<RPCMetrics>(invalid).is_err());
}

#[test]
fn operation_metrics_merge_progress_without_replacing_newer_snapshots() {
    let early = "2026-12-01T04:00:00Z";
    let late = "2026-12-01T04:01:00Z";
    let first: Metrics = serde_json::from_value(json!({
        "scanner": {
            "collected": early, "current_cycle": 17, "ongoing_buckets": 2, "cycle_complete_times": null,
            "life_time_ops": {"scan": 5}, "active": ["photos/2026"]
        },
        "batchJobs": {"collected": early, "Jobs": {"job-1": {"lastUpdate": early, "retryAttempts": 1}}},
        "siteResync": {"collected": early, "resyncStatus": "running", "failedBuckets": null}
    }))
    .unwrap();
    let second: Metrics = serde_json::from_value(json!({
        "scanner": {
            "collected": late, "current_cycle": 18, "ongoing_buckets": 3, "cycle_complete_times": [early],
            "life_time_ops": {"scan": 8}, "active": ["archive/2026"]
        },
        "batchJobs": {"collected": late, "Jobs": {"job-1": {"lastUpdate": late, "complete": true, "retryAttempts": 1}}},
        "siteResync": {"collected": late, "resyncStatus": "completed", "replicationCount": 4}
    }))
    .unwrap();
    let mut aggregate = Metrics::default();
    aggregate.merge(&first);
    aggregate.merge(&second);
    let older_jobs = first.batch_jobs.unwrap();
    aggregate.batch_jobs.as_mut().unwrap().merge(&older_jobs);
    let older_site = first.site_resync.unwrap();
    aggregate.site_resync.as_mut().unwrap().merge(&older_site);
    let scanner = aggregate.scanner.unwrap();
    assert_eq!(
        (
            scanner.current_cycle,
            scanner.ongoing_buckets,
            scanner.life_time_ops["scan"]
        ),
        (18, 3, 13)
    );
    assert_eq!(scanner.active_paths, ["archive/2026", "photos/2026"]);
    assert_eq!(
        serde_json::to_value(scanner).unwrap()["cycle_complete_times"],
        json!([early])
    );
    assert!(aggregate.batch_jobs.unwrap().jobs["job-1"].complete);
    assert_eq!(aggregate.site_resync.unwrap().replicated_count, 4);
}

#[test]
fn scanner_merging_keeps_the_longer_history_for_the_current_cycle() {
    let first = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let second = Timestamp::from_secs_nanos(1_700_000_030, 0);
    let mut newest = ScannerMetrics {
        collected_at: second,
        current_cycle: 18,
        ongoing_buckets: 3,
        ..Default::default()
    };
    assert!(serde_json::to_value(&newest).unwrap()["cycle_complete_times"].is_null());
    newest.merge(&ScannerMetrics {
        collected_at: first,
        current_cycle: 18,
        ongoing_buckets: 1,
        cycles_completed_at: vec![first],
        ..Default::default()
    });
    assert_eq!(newest.cycles_completed_at, [first]);
    newest.merge(&ScannerMetrics {
        collected_at: first,
        current_cycle: 17,
        ongoing_buckets: 2,
        cycles_completed_at: vec![first, second],
        ..Default::default()
    });
    assert_eq!(
        (newest.collected_at, newest.current_cycle, newest.ongoing_buckets),
        (second, 18, 3)
    );
    assert_eq!(newest.cycles_completed_at, [first]);
    assert!(serde_json::from_value::<ScannerMetrics>(json!({"cycle_complete_times": "2026-01-01T00:00:00Z"})).is_err());
}
