//! The forwarding of a peer stream: it carries the items, and it ends with the stream or with the context, whichever comes first.
use super::NotificationSys;
use super::peer_notification::forward_channel;
use crate::{
    AppState, BucketMetadata, EventArgs, MetricV2, NotificationRules, NotificationTargets, new_event_notifier,
};
use s3lite_ctx::Ctx;
use s3lite_ilm::{IlmSlots, new_transition_state};
use s3lite_service_core::internal::{event, store};
use s3lite_time::Timestamp;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::sync::mpsc;

#[tokio::test]
async fn the_items_of_a_stream_are_carried_until_the_stream_ends() {
    let (from_tx, from_rx) = mpsc::channel::<u32>(4);
    let (to_tx, mut to_rx) = mpsc::channel::<u32>(4);
    for item in [1, 2, 3] {
        from_tx.send(item).await.unwrap();
    }
    drop(from_tx);
    forward_channel(Ctx::background(), from_rx, to_tx).await;
    let mut carried = Vec::new();
    while let Some(item) = to_rx.recv().await {
        carried.push(item);
    }
    assert_eq!(carried, [1, 2, 3]);
}

#[tokio::test]
async fn a_context_that_is_done_ends_the_wait_for_the_next_item() {
    let (_from_tx, from_rx) = mpsc::channel::<u32>(4);
    let (to_tx, _to_rx) = mpsc::channel::<u32>(4);
    let ctx = Ctx::background().child();
    ctx.cancel();
    forward_channel(ctx, from_rx, to_tx).await;
}

#[tokio::test]
async fn a_context_that_is_done_ends_the_wait_for_room_to_send() {
    let (from_tx, from_rx) = mpsc::channel::<u32>(4);
    let (to_tx, _to_rx) = mpsc::channel::<u32>(1);
    let ctx = Ctx::background().child();
    let forwarding = tokio::spawn(forward_channel(ctx.clone(), from_rx, to_tx));
    // the first item fills the target, the second waits for room: both have left the stream when it has all its room again
    from_tx.send(1).await.unwrap();
    from_tx.send(2).await.unwrap();
    while from_tx.capacity() != 4 {
        tokio::task::yield_now().await;
    }
    ctx.cancel();
    forwarding.await.unwrap();
}

fn standalone_notification_system() -> NotificationSys {
    let app = Box::leak(Box::new(AppState::new()));
    NotificationSys::new(Vec::new(), vec![None], app)
}

#[tokio::test]
async fn peer_retries_clear_a_recovered_error_and_keep_the_exhausted_peers_error() {
    let group = super::peer_notification::with_n_peers(2).with_retries(2);
    let ctx = Ctx::background();
    let peers = [("recovering.invalid:9000", true), ("unavailable.invalid:9000", false)];
    let attempts = [Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0))];
    for (index, (address, recovers)) in peers.into_iter().enumerate() {
        let attempt = attempts[index].clone();
        group.spawn(&ctx, move || {
            let turn = attempt.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move {
                if recovers && turn > 0 { Ok(()) } else { Err(anyhow::anyhow!("{address} did not acknowledge the notification")) }
            })
        }, index, crate::pkg::net::parse_host(address).unwrap()).await;
    }
    let results = group.wait().await;
    assert_eq!(attempts.map(|count| count.load(Ordering::SeqCst)), [2, 2]);
    assert!(results[0].err.is_none());
    assert_eq!(results[1].host.string(), "unavailable.invalid:9000");
    assert!(results[1].err.as_ref().unwrap().to_string().contains("did not acknowledge"));
}

#[tokio::test]
async fn peer_metrics_skip_filtered_slots_and_keep_each_streams_order() {
    let sys = standalone_notification_system();
    let (left_tx, left_rx) = mpsc::channel(2);
    let (right_tx, right_rx) = mpsc::channel(2);
    for (peer, values, tx) in [("left", [1.0, 2.0], left_tx), ("right", [3.0, 4.0], right_tx)] {
        for value in values {
            tx.try_send(MetricV2 {
                value,
                static_labels: [("peer".to_owned(), peer.to_owned())].into(),
                ..Default::default()
            })
            .unwrap();
        }
    }

    let mut merged = sys.collect_peer_metrics(
        &Ctx::background(),
        vec![Some(left_rx), None, Some(right_rx)],
        &[None, None, None],
    );
    let (mut left, mut right) = (Vec::new(), Vec::new());
    while let Some(metric) = merged.recv().await {
        match metric.static_labels["peer"].as_str() {
            "left" => left.push(metric.value),
            "right" => right.push(metric.value),
            peer => panic!("unexpected peer {peer}"),
        }
    }
    assert_eq!(left, [1.0, 2.0]);
    assert_eq!(right, [3.0, 4.0]);
}

#[tokio::test]
async fn canceling_metric_collection_releases_a_peer_that_has_not_sent_anything() {
    let sys = standalone_notification_system();
    let ctx = Ctx::background().child();
    let (peer, peer_stream) = mpsc::channel(1);
    let mut merged = sys.collect_peer_metrics(&ctx, vec![Some(peer_stream)], &[None]);

    assert!(matches!(merged.try_recv(), Err(mpsc::error::TryRecvError::Empty)));
    ctx.cancel();

    assert!(merged.recv().await.is_none());
    assert!(peer.is_closed());
}

#[tokio::test]
async fn a_standalone_node_has_closed_remote_metric_streams_and_no_remote_peer() {
    let sys = standalone_notification_system();
    let ctx = Ctx::background();
    for mut stream in [
        sys.get_bucket_metrics(&ctx).await.unwrap(),
        sys.get_cluster_metrics(&ctx).await.unwrap(),
        sys.get_resource_metrics(&ctx).await.unwrap(),
    ] {
        assert!(stream.recv().await.is_none());
    }
    assert!(sys.rest_client_from_hash("photos/one.jpg").is_none());
}

#[tokio::test]
async fn a_standalone_lock_query_reports_only_the_requested_local_host() {
    let sys = standalone_notification_system();
    let app = sys.deps.process;
    let locker = Arc::new(crate::new_local_locker(app));
    let resource = "photos/one.jpg";
    locker.get_mutex().lock_map.insert(
        resource.to_owned(),
        vec![crate::LockRequesterInfo {
            name: resource.to_owned(),
            uid: "local-request".to_owned(),
            writer: true,
            ..Default::default()
        }],
    );
    *app.infra.lock_server.write() = Some(locker.clone());

    let locks = sys.get_locks(&Ctx::background(), "local.example:9000").await;
    locker.get_mutex().lock_map.clear();

    assert_eq!(locks.len(), 1);
    let local = locks[0].as_ref().unwrap();
    assert_eq!(local.addr, "local.example:9000");
    assert_eq!(local.locks.len(), 1);
    assert_eq!(local.locks[resource].len(), 1);
    assert_eq!(local.locks[resource][0].uid, "local-request");
    assert!(local.locks[resource][0].writer);
}

#[tokio::test]
async fn tier_reporting_keeps_the_local_snapshot() {
    let sys = standalone_notification_system();
    let ctx = Ctx::background();
    let app = sys.deps.process;
    let transition = new_transition_state(ctx.clone(), app);
    let updated_at = Timestamp::from_unix(1_700_000_000, 0).unwrap();
    let mut stats = crate::LastDayTierStats {
        updated_at,
        ..Default::default()
    };
    stats.bins[3].num_objects = 7;
    stats.bins[3].total_size = 256;
    transition.last_day_stats.lock().insert("Archive".to_owned(), stats);
    app.ilm.set_transition_state(transition.clone());

    let report = sys.get_last_day_tier_stats(&ctx).await;
    transition.last_day_stats.lock().clear();
    assert!(sys.get_last_day_tier_stats(&ctx).await.0.is_empty());
    assert_eq!(report.0.len(), 1);
    assert_eq!(report.0["Archive"].updated_at, updated_at);
    assert_eq!(report.0["Archive"].bins[3].num_objects, 7);
    assert_eq!(report.0["Archive"].bins[3].total_size, 256);
}

#[tokio::test]
async fn requesting_replication_mrf_for_a_foreign_node_returns_an_empty_stream() {
    let sys = standalone_notification_system();
    let mut mrf = sys
        .get_replication_mrf(&Ctx::background(), "photos", "another-node.example:9000")
        .await;
    assert!(mrf.recv().await.is_none());
}

#[test]
fn bucket_rules_replace_only_the_selected_bucket_and_keep_missing_config() {
    let app = Box::leak(Box::new(AppState::new()));
    let notifier = new_event_notifier(&Ctx::background(), app);
    let archived = event::TargetID {
        id: "archive".to_owned(),
        name: "webhook".to_owned(),
    };
    let indexed = event::TargetID {
        id: "index".to_owned(),
        name: "webhook".to_owned(),
    };
    notifier.add_rules_map(
        "photos",
        event::new_rules_map(&[event::OBJECT_CREATED_PUT], "incoming/*", archived.clone()),
    );
    notifier.add_rules_map(
        "audit",
        event::new_rules_map(&[event::OBJECT_CREATED_PUT], "*", archived.clone()),
    );

    notifier.set("photos", &BucketMetadata::default());
    {
        let rules = notifier.bucket_rules_map.read();
        assert!(
            rules["photos"]
                .match_(event::OBJECT_CREATED_PUT, "incoming/one.jpg")
                .contains(&archived)
        );
        assert!(
            rules["photos"]
                .match_(event::OBJECT_CREATED_PUT, "outgoing/one.jpg")
                .is_empty()
        );
    }

    let config = event::Config {
        queue_list: vec![event::Queue {
            common: event::Common {
                events: vec![event::OBJECT_CREATED_PUT],
                ..Default::default()
            },
            arn: event::ARN {
                target_id: indexed.clone(),
                region: "stored-region".to_owned(),
            },
        }],
        ..Default::default()
    };
    notifier.set(
        "photos",
        &BucketMetadata {
            notification_config: Some(Arc::new(config)),
            ..Default::default()
        },
    );
    {
        let rules = notifier.bucket_rules_map.read();
        let matched = rules["photos"].match_(event::OBJECT_CREATED_PUT, "outgoing/one.jpg");
        assert_eq!(matched, event::new_target_id_set(&[indexed]));
        assert!(
            rules["photos"]
                .match_(event::OBJECT_REMOVED_DELETE, "outgoing/one.jpg")
                .is_empty()
        );
    }
    notifier.deliver_entry(EventArgs {
        event_name: event::OBJECT_REMOVED_DELETE,
        bucket_name: "photos".to_owned(),
        ..Default::default()
    });
    assert_eq!(notifier.target_list().stats().total_events, 0);

    notifier.set(
        "photos",
        &BucketMetadata {
            notification_config: Some(Arc::new(event::Config::default())),
            ..Default::default()
        },
    );
    assert!(!notifier.bucket_rules_map.read().contains_key("photos"));
    assert!(
        notifier.bucket_rules_map.read()["audit"]
            .match_(event::OBJECT_CREATED_PUT, "log.json")
            .contains(&archived)
    );
    notifier.remove_notification("audit");
    assert!(notifier.bucket_rules_map.read().is_empty());
}

struct LocalTarget {
    id: event::TargetID,
    closes: AtomicUsize,
}

impl event::Target for LocalTarget {
    fn id(&self) -> event::TargetID {
        self.id.clone()
    }

    fn is_active(&self) -> anyhow::Result<bool> {
        Ok(true)
    }

    fn save(&self, _: event::Event) -> anyhow::Result<()> {
        panic!("delivering an event is outside the target removal path")
    }

    fn send_from_store(&self, _: store::Key) -> anyhow::Result<()> {
        panic!("replaying an event is outside the target removal path")
    }

    fn close(&self) -> anyhow::Result<()> {
        self.closes.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn store(&self) -> Option<&dyn store::Store<event::Event>> {
        None
    }
}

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
    let handle = super::new_notification_handle(EndpointServerPools::default(), app);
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

    let concrete = super::notification_system(&app.notify);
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
    use super::peer_notification::offline_server_properties;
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
    use super::peer_notification::{node_url, speed_test_failure};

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
