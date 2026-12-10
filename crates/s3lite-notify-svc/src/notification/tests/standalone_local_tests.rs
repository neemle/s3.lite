use super::*;

#[test]
fn removing_all_targets_closes_each_once_and_clears_the_arn_list() {
    let app = Box::leak(Box::new(AppState::new()));
    let notifier = new_event_notifier(&Ctx::background(), app);
    let archive = Arc::new(LocalTarget {
        id: event::TargetID {
            id: "archive".to_owned(),
            name: "webhook".to_owned(),
        },
        closes: AtomicUsize::new(0),
    });
    let index = Arc::new(LocalTarget {
        id: event::TargetID {
            id: "index".to_owned(),
            name: "webhook".to_owned(),
        },
        closes: AtomicUsize::new(0),
    });
    notifier
        .target_list()
        .add_entry(vec![archive.clone(), index.clone()])
        .unwrap();
    let mut arns = notifier.get_arn_list();
    arns.sort();
    assert_eq!(arns, ["arn:s3lite:sqs::archive:webhook", "arn:s3lite:sqs::index:webhook"]);
    assert_eq!(notifier.targets().len(), 2);

    notifier.remove_all_bucket_targets();
    notifier.remove_all_bucket_targets();

    assert!(notifier.get_arn_list().is_empty());
    assert!(notifier.targets().is_empty());
    assert_eq!(archive.closes.load(Ordering::Relaxed), 1);
    assert_eq!(index.closes.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn standalone_peer_only_reports_are_empty_through_the_installed_handle() {
    use crate::{CollectMetricsOpts, EndpointServerPools, admin_types};

    let app = Box::leak(Box::new(AppState::new()));
    let handle = super::super::new_notification_handle(EndpointServerPools::default(), app);
    app.notify.notification_sys.svc_set(Some(handle.clone()));
    let ctx = Ctx::background();

    assert!(handle.peer_clients().is_empty());
    assert_eq!(handle.get_peer_online_count(), (1, 0));
    assert!(handle.get_cp_us(&ctx).await.is_empty());
    assert!(handle.get_net_info(&ctx).await.is_empty());
    assert!(handle.get_partitions(&ctx).await.is_empty());
    assert!(handle.get_os_info(&ctx).await.is_empty());
    assert!(handle.get_mem_info(&ctx).await.is_empty());
    assert!(handle.get_proc_info(&ctx).await.is_empty());
    assert!(handle.get_sys_config(&ctx).await.is_empty());
    assert!(handle.get_sys_services(&ctx).await.is_empty());
    assert!(handle.get_sys_errors(&ctx).await.is_empty());
    assert!(handle.server_info(&ctx, true).await.is_empty());
    assert!(
        handle
            .get_metrics(&ctx, admin_types::MetricType(1), CollectMetricsOpts::default())
            .await
            .is_empty()
    );
    assert!(handle.netperf(&ctx, std::time::Duration::from_secs(1)).await.is_empty());

    let concrete = super::super::notification_system(&app.notify);
    assert!(std::ptr::eq(concrete.deps.process, &*app));
    assert!(concrete.all_peer_clients.is_empty());
}

#[tokio::test]
async fn standalone_bucket_and_reload_reports_distinguish_absent_stats_and_local_acknowledgement() {
    use crate::{ClusterUsageReports, ServiceControlBroadcast};
    use s3lite_service_core::internal::bucket::bandwidth::Monitor;

    let sys = standalone_notification_system();
    let ctx = Ctx::background();
    let app = sys.deps.process;
    let monitor = Arc::new(Monitor {
        buckets_throttle: Default::default(),
        buckets_measurement: Default::default(),
        bucket_moving_avg_ticker: Default::default(),
        ctx: ctx.to_token(),
        node_count: 1,
    });
    app.repl.bucket_monitor.svc_set(Some(monitor));

    let usage: &dyn ClusterUsageReports = &sys;
    assert!(usage.get_cluster_bucket_stats(&ctx, "photos").await.is_empty());
    let report = usage.get_bandwidth_reports(&ctx, &["photos".to_owned()]).await;
    assert!(report.bucket_stats.is_empty());

    let service: &dyn ServiceControlBroadcast = &sys;
    let replies = service.reload_site_replication_config(&ctx).await;
    assert_eq!(replies.len(), 1);
    assert!(replies[0].is_none());
}

#[tokio::test]
async fn standalone_service_freeze_reuses_the_local_gate_until_the_last_release() {
    use crate::ServiceControlBroadcast;

    let sys = standalone_notification_system();
    let life = &sys.deps.process.life;
    let service: &dyn ServiceControlBroadcast = &sys;
    let ctx = Ctx::background();
    assert!(life.service_freeze.svc_arc().is_err());

    let replies = service.service_freeze(&ctx, true).await;
    assert!(replies.iter().all(|reply| reply.err.is_none()));
    let gate = life.service_freeze.svc_arc().unwrap();
    service.service_freeze(&ctx, true).await;
    service.service_freeze(&ctx, false).await;
    assert_eq!(life.service_freeze_cnt.load(Ordering::SeqCst), 1);
    assert!(Arc::ptr_eq(&gate, &life.service_freeze.svc_arc().unwrap()));
    service.service_freeze(&ctx, false).await;
    assert_eq!(life.service_freeze_cnt.load(Ordering::SeqCst), 0);
    assert!(life.service_freeze.svc_arc().is_err());
}

#[test]
fn offline_server_report_retains_only_its_own_drive_endpoints_and_slots() {
    use super::super::peer_notification::offline_server_properties;
    use crate::{Endpoint, EndpointServerPools, Endpoints, PoolEndpoints, admin_types};

    fn drive(host: &str, path: &str, pool: i64, set: i64, disk: i64) -> Endpoint {
        Endpoint {
            url: s3lite_urlkit::URL {
                scheme: "http".to_owned(),
                host: host.to_owned(),
                path: path.to_owned(),
                ..Default::default()
            },
            pool_idx: pool,
            set_idx: set,
            disk_idx: disk,
            ..Default::default()
        }
    }

    let offline = "archive.example:9000";
    let other = "backup.example:9000";
    let endpoints = EndpointServerPools(vec![
        PoolEndpoints {
            endpoints: Endpoints(vec![
                drive(other, "/drive-a", 0, 0, 0),
                drive(offline, "/drive-b", 0, 1, 2),
            ]),
            ..Default::default()
        },
        PoolEndpoints {
            endpoints: Endpoints(vec![drive(offline, "/drive-c", 1, 2, 3)]),
            ..Default::default()
        },
    ]);

    let offline_state = admin_types::ITEM_OFFLINE.to_string();
    let server = offline_server_properties(&endpoints, offline.to_owned());
    assert_eq!(server.endpoint, offline);
    assert_eq!(server.state, offline_state);
    let disks: Vec<_> = server
        .disks
        .iter()
        .map(|disk| {
            (
                disk.endpoint.as_str(),
                disk.state.as_str(),
                disk.pool_index,
                disk.set_index,
                disk.disk_index,
            )
        })
        .collect();
    assert_eq!(
        disks,
        [
            (
                "http://archive.example:9000/drive-b",
                offline_state.as_str(),
                0,
                1,
                2
            ),
            (
                "http://archive.example:9000/drive-c",
                offline_state.as_str(),
                1,
                2,
                3
            ),
        ]
    );

    let unknown = offline_server_properties(&endpoints, "new.example:9000".to_owned());
    assert_eq!(unknown.state, offline_state);
    assert!(unknown.disks.is_empty());
}

#[test]
fn diagnostic_labels_use_the_node_transport_and_keep_failure_details() {
    use super::super::peer_notification::{node_url, speed_test_failure};

    let sys = standalone_notification_system();
    assert_eq!(
        node_url(sys.node_scheme(), "node.example:9000".to_owned()),
        "http://node.example:9000"
    );
    sys.deps.process.cells.rt.is_tls.store(true, Ordering::SeqCst);
    assert_eq!(
        node_url(sys.node_scheme(), "[2001:db8::1]:9000".to_owned()),
        "https://[2001:db8::1]:9000"
    );

    let failure = speed_test_failure(anyhow::anyhow!("diagnostic unavailable"));
    assert_eq!(failure.error, "diagnostic unavailable");
    assert_eq!((failure.uploads, failure.downloads), (0, 0));
}
