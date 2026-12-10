use super::*;

#[tokio::test]
async fn a_standalone_node_does_not_include_itself_in_remote_metrics() {
    let app = app();
    *app.cells.rt.srv_addr.write() = "local.example:9000".to_owned();

    let report = collect_remote_metrics(
        &app.notify,
        app.host_ports(),
        &Ctx::background(),
        admin_types::METRICS_RPC,
        &CollectMetricsOpts::default(),
    )
    .await;

    assert!(report.realtime_metrics.hosts.is_empty());
    assert!(report.realtime_metrics.errors.is_empty());
    assert!(report.by_host.is_empty());
    assert!(report.aggregated.metrics.rpc.is_none());
}

#[tokio::test]
async fn the_local_report_includes_only_the_requested_state_and_drive_groups() {
    let app = app();
    let host = "local.example:9000";
    *app.cells.rt.srv_addr.write() = host.into();
    let requested = admin_types::METRICS_SCANNER | admin_types::METRICS_OS | admin_types::METRICS_DISK;
    let report = collect_local_metrics(app, requested, &CollectMetricsOpts::default()).await;

    assert_eq!(report.realtime_metrics.hosts, [host]);
    let groups = &report.by_host[host];
    assert!(groups.metrics.scanner.is_some());
    assert!(groups.metrics.os.is_some());
    assert_eq!(groups.metrics.disk.as_ref().unwrap().n_disks, 0);
    assert!(groups.metrics.cpu.is_none());
    assert!(groups.batch_jobs.is_none());
    assert!(report.realtime_metrics.by_disk.is_empty());
}

#[tokio::test]
async fn a_host_filter_can_exclude_the_node_before_collecting_any_metrics() {
    let app = app();
    let requested = admin_types::METRICS_SCANNER | admin_types::METRICS_OS;
    let options = CollectMetricsOpts { hosts: HashSet::from(["another-node:9000".into()]), ..Default::default() };
    let report = collect_local_metrics(app, requested, &options).await;
    assert!(report.by_host.is_empty());
    assert!(report.realtime_metrics.hosts.is_empty());
    assert!(report.aggregated.metrics.scanner.is_none());
    assert!(report.aggregated.metrics.os.is_none());
}

#[tokio::test]
async fn a_distributed_node_returns_an_empty_remote_report_when_no_peers_respond() {
    let app = app();
    app.cells.rt.is_dist_erasure.store(true, std::sync::atomic::Ordering::SeqCst);
    app.notify.notification_sys.svc_set(Some(std::sync::Arc::new(crate::NoPeers)));
    let report = collect_remote_metrics(
        &app.notify,
        app.host_ports(),
        &Ctx::background(),
        admin_types::METRICS_RPC,
        &CollectMetricsOpts::default(),
    )
    .await;
    assert!(report.by_host.is_empty());
    assert!(report.realtime_metrics.hosts.is_empty());
}

#[test]
fn a_drive_projects_nonzero_lifetime_and_recent_operations_independently() {
    let drive = admin_types::Disk {
        metrics: Some(admin_types::DiskMetrics {
            api_calls: [("Read".to_owned(), 11), ("List".to_owned(), 0)].into(),
            last_minute: [
                (
                    "Read".to_owned(),
                    admin_types::TimedAction {
                        bytes: 512,
                        ..Default::default()
                    },
                ),
                (
                    "List".to_owned(),
                    admin_types::TimedAction {
                        count: 2,
                        acc_time: 80,
                        min_time: 30,
                        max_time: 50,
                        bytes: 160,
                    },
                ),
            ]
            .into(),
            ..Default::default()
        }),
        ..Default::default()
    };
    let counters = admin_types::DiskIOStats {
        read_i_os: 13,
        flush_ticks: 9,
        ..Default::default()
    };

    let metric = online_drive_metric(&drive, Some(counters.clone()));

    assert_eq!((metric.n_disks, metric.healing, metric.offline), (1, 0, 0));
    assert_eq!(metric.life_time_ops, HashMap::from([("Read".to_owned(), 11)]));
    assert_eq!(metric.last_minute.operations.len(), 1);
    let list = &metric.last_minute.operations["List"];
    assert_eq!(
        (list.count, list.acc_time, list.min_time, list.max_time, list.bytes),
        (2, 80, 30, 50, 160)
    );
    assert_eq!(metric.io_stats, counters);
}

#[test]
fn peer_report_merge_aggregates_shared_counters_and_preserves_host_details() {
    let report = |host: &str, count, disk_reads, error: &str, final_| {
        let mut report = RealtimeMetrics::default();
        report.realtime_metrics.hosts.push(host.to_owned());
        report.realtime_metrics.errors.push(error.to_owned());
        report.realtime_metrics.final_ = final_;
        report.realtime_metrics.by_disk.insert(
            "shared".to_owned(),
            admin_types::DiskMetric {
                n_disks: 1,
                life_time_ops: [("Read".to_owned(), disk_reads)].into(),
                ..Default::default()
            },
        );
        report.aggregated.metrics.rpc = Some(admin_types::RPCMetrics {
            connected: count,
            ..Default::default()
        });
        report.by_host.insert(host.to_owned(), report.aggregated.clone());
        report
    };
    let reports = [
        report("first", 2, 3, "first detail", false),
        report("second", 5, 7, "second detail", true),
    ];

    let result = merge_reports(&reports);

    assert_eq!(result.realtime_metrics.hosts, ["first", "second"]);
    assert_eq!(result.realtime_metrics.errors, ["first detail", "second detail"]);
    assert!(result.realtime_metrics.final_);
    assert_eq!(result.aggregated.metrics.rpc.as_ref().unwrap().connected, 7);
    assert_eq!(result.by_host["first"].metrics.rpc.as_ref().unwrap().connected, 2);
    assert_eq!(result.by_host["second"].metrics.rpc.as_ref().unwrap().connected, 5);
    let disk = &result.realtime_metrics.by_disk["shared"];
    assert_eq!(disk.n_disks, 2);
    assert_eq!(disk.life_time_ops["Read"], 10);
}
