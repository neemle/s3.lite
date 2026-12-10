use super::*;

#[tokio::test]
async fn account_notifications_route_regular_temporary_and_service_credentials() {
    let mut peer = GridPeer::connect().await;
    let client = peer_client(&peer);
    let ctx = grid::Ctx::from(peer.ctx.to_token());
    notice(
        &mut peer.wire,
        client.load_user_by_access_key(&ctx, "session-access", true),
        grid::HANDLER_LOAD_USER,
        &[(PEER_REST_USER, "session-access"), (PEER_REST_USER_TEMP, "true")],
    )
    .await;
    notice(
        &mut peer.wire,
        client.delete_user(&ctx, "retired-access"),
        grid::HANDLER_DELETE_USER,
        &[(PEER_REST_USER, "retired-access")],
    )
    .await;
    notice(
        &mut peer.wire,
        client.load_service_account(&ctx, "worker-access"),
        grid::HANDLER_LOAD_SERVICE_ACCOUNT,
        &[(PEER_REST_USER, "worker-access")],
    )
    .await;
    notice(
        &mut peer.wire,
        client.delete_service_account(&ctx, "old-worker-access"),
        grid::HANDLER_DELETE_SERVICE_ACCOUNT,
        &[(PEER_REST_USER, "old-worker-access")],
    )
    .await;
}

#[tokio::test]
async fn pool_notifications_send_rebalance_and_multipart_cleanup_to_distinct_handlers() {
    let mut peer = GridPeer::connect().await;
    let client = peer_client(&peer);
    let ctx = grid::Ctx::from(peer.ctx.to_token());
    notice(
        &mut peer.wire,
        client.reload_pool_meta(&ctx),
        grid::HANDLER_RELOAD_POOL_META,
        &[],
    )
    .await;
    notice(
        &mut peer.wire,
        client.load_rebalance_meta(&ctx, true),
        grid::HANDLER_LOAD_REBALANCE_META,
        &[(PEER_REST_START_REBALANCE, "true")],
    )
    .await;
    notice(
        &mut peer.wire,
        client.stop_rebalance(&ctx),
        grid::HANDLER_STOP_REBALANCE,
        &[],
    )
    .await;
    notice(
        &mut peer.wire,
        client.delete_upload_id(&ctx, "completed-upload"),
        grid::HANDLER_CLEAR_UPLOAD_ID,
        &[(PEER_REST_UPLOAD_ID, "completed-upload")],
    )
    .await;
    notice(
        &mut peer.wire,
        client.reload_site_replication_config(&ctx),
        grid::HANDLER_RELOAD_SITE_REPLICATION_CONFIG,
        &[],
    )
    .await;
    notice(
        &mut peer.wire,
        client.load_transition_tier_config(&ctx),
        grid::HANDLER_LOAD_TRANSITION_TIER_CONFIG,
        &[],
    )
    .await;
}

#[tokio::test]
async fn bucket_admin_calls_preserve_the_remote_peers_state_and_operation_flags() {
    let mut peer = GridPeer::connect().await;
    let client = new_peer_s3_client(
        Node {
            grid_host: peer.remote.into(),
            ..Default::default()
        },
        Arc::new(ConnectedHost(peer.manager.clone())),
    );
    let retired = BucketOptions {
        deleted: true,
        ..Default::default()
    };
    let pool = grid::new_array_of(BucketInfo::default);
    let listed = pool.new_with(vec![
        BucketInfo {
            name: "archive".into(),
            ..Default::default()
        },
        BucketInfo {
            name: "catalog".into(),
            ..Default::default()
        },
    ]);
    let (result, request) = grid_request(
        &mut peer.wire,
        client.list_buckets(&peer.ctx, retired.clone()),
        grid::HANDLER_LIST_BUCKETS,
        None,
        Ok(listed.marshal_msg(Vec::new()).unwrap()),
    )
    .await;
    let mut options = BucketOptions::default();
    assert!(options.unmarshal_msg(&request).unwrap().is_empty());
    assert!(options.deleted);
    let names: Vec<_> = result.unwrap().into_iter().map(|entry| entry.name).collect();
    assert_eq!(names, ["archive", "catalog"]);

    let volume = VolInfo {
        name: "archive".into(),
        ..Default::default()
    };
    let (result, request) = grid_request(
        &mut peer.wire,
        client.get_bucket_info(&peer.ctx, "archive", retired),
        grid::HANDLER_HEAD_BUCKET,
        None,
        Ok(volume.marshal_msg(Vec::new()).unwrap()),
    )
    .await;
    let args = fields(&request);
    assert_eq!(args.get_value(PEER_S3_BUCKET), "archive");
    assert_eq!(args.get_value(PEER_S3_BUCKET_DELETED), "true");
    assert_eq!(result.unwrap().name, "archive");

    notice(
        &mut peer.wire,
        client.make_bucket(
            &peer.ctx,
            "catalog",
            MakeBucketOptions {
                force_create: true,
                ..Default::default()
            },
        ),
        grid::HANDLER_MAKE_BUCKET,
        &[(PEER_S3_BUCKET, "catalog"), (PEER_S3_BUCKET_FORCE_CREATE, "true")],
    )
    .await;
    notice(
        &mut peer.wire,
        client.delete_bucket(
            &peer.ctx,
            "archive",
            DeleteBucketOptions {
                force: true,
                ..Default::default()
            },
        ),
        grid::HANDLER_DELETE_BUCKET,
        &[(PEER_S3_BUCKET, "archive"), (PEER_S3_BUCKET_FORCE_DELETE, "true")],
    )
    .await;

    let heal = HealOpts {
        dry_run: true,
        remove: false,
        ..Default::default()
    };
    let (result, args) = diagnostic(
        &mut peer.wire,
        client.heal_bucket(&peer.ctx, "catalog", heal),
        grid::HANDLER_HEAL_BUCKET,
        json!({ "bucket": "catalog", "diskCount": 4 }),
    )
    .await;
    assert_eq!(args.get_value(PEER_S3_BUCKET_DRY_RUN), "true");
    assert_eq!(args.get_value(PEER_S3_BUCKET_DELETED), "false");
    assert_eq!(result.bucket, "catalog");
    assert_eq!(result.disk_count, 4);
}
