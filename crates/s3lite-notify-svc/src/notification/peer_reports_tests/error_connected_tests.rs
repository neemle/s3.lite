use super::*;

#[tokio::test]
async fn a_canceled_notification_keeps_its_error_and_does_not_retry() {
    use super::super::peer_notification::with_n_peers;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let calls = Arc::new(AtomicUsize::new(0));
    let attempts = calls.clone();
    let ctx = Ctx::background().child();
    ctx.cancel();
    let group = with_n_peers(1);
    group
        .spawn(
            &ctx,
            move || {
                attempts.fetch_add(1, Ordering::SeqCst);
                Box::pin(async { Err(anyhow::anyhow!("peer notification canceled")) })
            },
            0,
            parse_host("peer.example.invalid:9000").unwrap(),
        )
        .await;
    let results = group.wait().await;
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(results[0].host.string(), "peer.example.invalid:9000");
    assert_eq!(
        results[0].err.as_ref().unwrap().to_string(),
        "peer notification canceled"
    );
}

#[tokio::test]
async fn cancellation_during_the_last_attempt_preserves_its_error() {
    use super::super::peer_notification::with_n_peers;

    let ctx = Ctx::background().child();
    let call_ctx = ctx.clone();
    let peer = parse_host("peer.example.invalid:9000").unwrap();
    let group = with_n_peers(1).with_retries(1);
    group.spawn(
        &ctx,
        move || {
            call_ctx.cancel();
            Box::pin(async { Err(anyhow::anyhow!("peer call canceled in flight")) })
        },
        0,
        peer,
    ).await;
    let errors = group.wait().await;
    assert!(ctx.is_cancelled());
    assert_eq!(errors[0].err.as_ref().unwrap().to_string(), "peer call canceled in flight");
}

#[tokio::test]
async fn server_reporting_keeps_the_connected_peers_response_and_marks_a_missing_peer_offline() {
    let app = Box::leak(Box::new(AppState::new()));
    let ctx = Ctx::background().child();
    let (_, remote) = grid_endpoints();
    let mut report = grid::JSON::default();
    report.set(Some(Box::new(admin_types::ServerProperties {
        endpoint: remote.strip_prefix("http://").unwrap().into(),
        state: admin_types::ITEM_ONLINE.to_string(),
        version: "RELEASE.2026-11-28T00-00-00Z".into(),
        ..Default::default()
    })));
    let (connected, responder) = connected_peer(
        app,
        &ctx,
        vec![RpcReply {
            handler: grid::HANDLER_SERVER_INFO,
            fields: &[("metrics", "true")],
            payload: report.marshal_msg(Vec::new()).unwrap(),
        }],
    )
    .await;
    let disconnected = peer(app, "http://node-offline.invalid:9000", false);
    let sys = NotificationSys::new(
        vec![connected.clone(), disconnected.clone()],
        vec![None, Some(connected), Some(disconnected)],
        app,
    );
    assert_eq!(sys.get_peer_online_count(), (2, 1));
    let handle: &dyn crate::NotificationHandle = &sys;
    let reports = handle
        .server_info(&ctx.with_timeout(Duration::from_secs(2)), true)
        .await;
    assert_eq!(reports.len(), 2);
    assert_eq!(reports[0].endpoint, remote.strip_prefix("http://").unwrap());
    assert_eq!(reports[0].version, "RELEASE.2026-11-28T00-00-00Z");
    assert_eq!(reports[0].state, admin_types::ITEM_ONLINE.to_string());
    assert_eq!(reports[1].endpoint, "node-offline.invalid:9000");
    assert_eq!(reports[1].state, admin_types::ITEM_OFFLINE.to_string());

    ctx.cancel();
    responder.await.unwrap();
}

#[tokio::test]
async fn an_iam_broadcast_names_the_changed_entity_and_returns_the_peer_acknowledgement() {
    let app = Box::leak(Box::new(AppState::new()));
    let ctx = Ctx::background().child();
    let (peer, responder) = connected_peer(
        app,
        &ctx,
        vec![
            acknowledgement(grid::HANDLER_LOAD_POLICY, &[("policy", "monitoring")]),
            acknowledgement(grid::HANDLER_DELETE_POLICY, &[("policy", "old-monitoring")]),
            acknowledgement(
                grid::HANDLER_LOAD_POLICY_MAPPING,
                &[("user-or-group", "operators"), ("user-type", "0"), ("is-group", "true")],
            ),
            acknowledgement(
                grid::HANDLER_LOAD_USER,
                &[("user", "temporary-operator"), ("user-temp", "true")],
            ),
            acknowledgement(grid::HANDLER_DELETE_USER, &[("user", "retired-operator")]),
            acknowledgement(grid::HANDLER_LOAD_GROUP, &[("group", "operators")]),
            acknowledgement(grid::HANDLER_LOAD_SERVICE_ACCOUNT, &[("user", "automation")]),
            acknowledgement(grid::HANDLER_DELETE_SERVICE_ACCOUNT, &[("user", "old-automation")]),
        ],
    )
    .await;
    let address = peer.host.string();
    let sys = NotificationSys::new(vec![peer.clone()], vec![None, Some(peer)], app);
    let handle: &dyn crate::NotificationHandle = &sys;
    for result in [
        handle.load_policy(&ctx, "monitoring").await,
        handle.delete_policy(&ctx, "old-monitoring").await,
        handle
            .load_policy_mapping(&ctx, "operators", s3lite_types::reloc::iam::REG_USER, true)
            .await,
        handle.load_user_by_access_key(&ctx, "temporary-operator", true).await,
        handle.delete_user(&ctx, "retired-operator").await,
        handle.load_group(&ctx, "operators").await,
        handle.load_service_account(&ctx, "automation").await,
        handle.delete_service_account(&ctx, "old-automation").await,
    ] {
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].host.string(), address);
        assert!(result[0].err.is_none(), "{:?}", result[0].err);
    }
    ctx.cancel();
    responder.await.unwrap();
}

#[tokio::test]
async fn report_streams_forward_the_connected_peers_metrics_and_close_when_it_finishes() {
    let app = Box::leak(Box::new(AppState::new()));
    let ctx = Ctx::background().child();
    let replies = [
        (grid::HANDLER_GET_PEER_METRICS, [3.0, 5.0]),
        (grid::HANDLER_GET_PEER_BUCKET_METRICS, [7.0, 11.0]),
        (grid::HANDLER_GET_RESOURCE_METRICS, [13.0, 17.0]),
    ]
    .into_iter()
    .map(|(handler, values)| {
        let mut array = grid::new_array_of(crate::MetricV2::default).new();
        array.value().extend(values.map(|value| crate::MetricV2 {
            value,
            ..Default::default()
        }));
        RpcReply {
            handler,
            fields: &[],
            payload: array.marshal_msg(Vec::new()).unwrap(),
        }
    })
    .collect();
    let (connected, responder) = connected_peer(app, &ctx, replies).await;
    let offline = peer(app, "http://node-offline.invalid:9000", false);
    let sys = NotificationSys::new(
        vec![connected.clone(), offline.clone()],
        vec![None, Some(connected), Some(offline)],
        app,
    );
    let handle: &dyn crate::NotificationHandle = &sys;
    for (mut stream, expected) in [
        (handle.get_cluster_metrics(&ctx).await.unwrap(), [3.0, 5.0]),
        (handle.get_bucket_metrics(&ctx).await.unwrap(), [7.0, 11.0]),
        (handle.get_resource_metrics(&ctx).await.unwrap(), [13.0, 17.0]),
    ] {
        let mut report = Vec::new();
        while let Some(metric) = stream.recv().await {
            report.push(metric.value);
        }
        assert_eq!(report, expected);
    }
    ctx.cancel();
    responder.await.unwrap();
}
