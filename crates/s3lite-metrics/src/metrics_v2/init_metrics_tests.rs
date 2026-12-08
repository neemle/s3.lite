use crate::internal::{dsync::LockArgs, http::ResponseStats};
use crate::{AppState, COMMIT_ID, NoPeers, VERSION, init_metrics_v2, new_local_locker};
use s3lite_ctx::Ctx;
use s3lite_promkit::Sample;
use std::sync::{Arc, atomic::Ordering};
use std::time::Duration;

fn find<'a>(samples: &'a [Sample], name: &str, labels: &[(&str, &str)]) -> &'a Sample {
    samples
        .iter()
        .find(|sample| {
            sample.name == name
                && labels.iter().all(|&(key, value)| {
                    sample
                        .labels
                        .iter()
                        .any(|(label, label_value)| label == key && label_value == value)
                })
        })
        .unwrap_or_else(|| panic!("missing sample {name}{labels:?}"))
}

#[tokio::test]
async fn kms_metrics_expose_successes_client_errors_and_service_failures() {
    use crate::internal::kms::{CreateKeyRequest, GenerateKeyRequest, new_builtin};
    use crate::{MetricsGroupOpts, get_kms_metrics, get_kms_node_metrics};

    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let options = MetricsGroupOpts {
        depend_global_kms: true,
        ..Default::default()
    };
    assert!(get_kms_node_metrics(app, options).get_value().await.is_empty());

    let kms = new_builtin("test-key", &[21; 32]).unwrap();
    assert!(kms.generate_key(&mut GenerateKeyRequest::default()).await.is_ok());
    let mut missing = GenerateKeyRequest {
        name: "missing".into(),
        ..Default::default()
    };
    assert!(kms.generate_key(&mut missing).await.is_err());
    assert!(
        kms.create_key(&CreateKeyRequest {
            name: "another-key".into()
        })
        .await
        .is_err()
    );
    app.cells.cfg.kms.svc_set(Some(Arc::from(kms)));

    let status = get_kms_node_metrics(app, options).get_value().await;
    assert_eq!(status.len(), 1);
    assert_eq!(status[0].description.name, "online");
    assert_eq!(status[0].value, 1.0);
    let metrics = get_kms_metrics(app, options).get_value().await;
    let counters: std::collections::HashMap<_, _> = metrics
        .iter()
        .map(|metric| (metric.description.name.as_ref(), metric.value))
        .collect();
    assert_eq!(
        counters,
        std::collections::HashMap::from([
            ("request_success", 1.0),
            ("request_error", 1.0),
            ("request_failure", 1.0),
        ])
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn init_wires_node_cluster_and_bucket_collectors_to_local_statistics() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    app.notify.notification_sys.svc_set(Some(Arc::new(NoPeers)));
    app.cells.rt.is_dist_erasure.store(true, Ordering::SeqCst);
    let lock_server = Arc::new(new_local_locker(app));
    let lock = |name: &str| LockArgs {
        uid: name.into(),
        resources: vec![name.into()],
        ..Default::default()
    };
    assert!(
        lock_server
            .r_lock(Ctx::background().to_token(), lock("objects/read"))
            .await
            .unwrap()
    );
    assert!(
        lock_server
            .lock_exclusive(Ctx::background().to_token(), lock("objects/write"))
            .await
            .unwrap()
    );
    lock_server.expire_old_locks(Duration::from_secs(60));
    app.infra.lock_server.svc_set(Some(lock_server));

    let response = ResponseStats::new(200, Duration::from_millis(15));
    app.tele.http_stats.update_stats("HeadBucket", &response);
    app.tele.bucket_conn_stats.inc_s3_input_bytes("photos", 23);
    app.tele
        .bucket_http_stats
        .update_http_stats("photos", "PutObjectTagging", None);
    app.tele
        .bucket_http_stats
        .update_http_stats("photos", "PutObjectTagging", Some(&response));
    app.tiers.tier_metrics.log_success("warm");
    app.tiers.tier_metrics.log_failure("warm");
    init_metrics_v2(app);

    let node = app.tele.node_collector.read().clone().unwrap().samples().await;
    assert_eq!(
        find(&node, "s3lite_s3_requests_total", &[("api", "headbucket")]).value,
        1.0
    );
    assert_eq!(find(&node, "s3lite_locks_read_total", &[]).value, 1.0);
    assert_eq!(find(&node, "s3lite_locks_write_total", &[]).value, 1.0);
    assert_eq!(find(&node, "s3lite_locks_total", &[]).value, 2.0);
    assert_eq!(find(&node, "s3lite_cluster_nodes_online_total", &[]).value, 0.0);
    assert_eq!(find(&node, "s3lite_cluster_nodes_offline_total", &[]).value, 0.0);
    find(&node, "s3lite_software_version_info", &[("version", VERSION)]);
    find(&node, "s3lite_software_commit_info", &[("commit", COMMIT_ID)]);
    assert_eq!(
        find(&node, "s3lite_node_tier_requests_success", &[("tier", "warm")]).value,
        1.0
    );
    assert_eq!(
        find(&node, "s3lite_node_tier_requests_failure", &[("tier", "warm")]).value,
        1.0
    );

    let cluster = app.tele.cluster_collector.read().clone().unwrap().samples().await;
    assert!(find(&cluster, "s3lite_node_go_routine_total", &[]).value >= 1.0);
    assert!(find(&cluster, "s3lite_node_process_uptime_seconds", &[]).value >= 0.0);
    assert!(
        find(
            &cluster,
            "s3lite_s3_requests_ttfb_seconds_distribution",
            &[("api", "headbucket"), ("le", "+Inf")]
        )
        .value
            >= 1.0
    );

    let buckets = app.tele.bucket_collector.read().clone().unwrap().samples().await;
    assert_eq!(
        find(&buckets, "s3lite_bucket_traffic_received_bytes", &[("bucket", "photos")]).value,
        23.0
    );
    assert_eq!(
        find(
            &buckets,
            "s3lite_bucket_requests_total",
            &[("bucket", "photos"), ("api", "putobjecttagging")]
        )
        .value,
        1.0
    );
    assert_eq!(
        find(
            &buckets,
            "s3lite_bucket_requests_ttfb_seconds_distribution",
            &[("bucket", "photos"), ("api", "putobjecttagging"), ("le", "+Inf")]
        )
        .value,
        1.0
    );
}
