use super::*;

#[tokio::test]
async fn missing_remote_bucket_reports_a_typed_drive_error() {
    let mut peer = GridPeer::connect().await;
    let client = new_peer_s3_client(
        Node {
            grid_host: peer.remote.into(),
            ..Default::default()
        },
        Arc::new(ConnectedHost(peer.manager.clone())),
    );
    let (result, request) = grid_request(
        &mut peer.wire,
        client.get_bucket_info(&peer.ctx, "removed", BucketOptions::default()),
        grid::HANDLER_HEAD_BUCKET,
        None,
        Err(StorageError::VolumeNotFound),
    )
    .await;
    assert_eq!(fields(&request).get_value(PEER_S3_BUCKET), "removed");
    assert_eq!(
        result.unwrap_err().downcast_ref::<StorageError>(),
        Some(&StorageError::VolumeNotFound)
    );
}

#[tokio::test]
async fn bucket_management_surfaces_the_peers_refusal_for_each_operation() {
    let mut peer = GridPeer::connect().await;
    let client = new_peer_s3_client(
        Node {
            grid_host: peer.remote.into(),
            ..Default::default()
        },
        Arc::new(ConnectedHost(peer.manager.clone())),
    );
    let exists = StorageError::VolumeExists;
    let (created, _) = grid_request(
        &mut peer.wire,
        client.make_bucket(&peer.ctx, "catalog", MakeBucketOptions::default()),
        grid::HANDLER_MAKE_BUCKET,
        None,
        Err(exists),
    )
    .await;
    assert_eq!(created.unwrap_err().downcast_ref::<StorageError>(), Some(&exists));

    let nonempty = StorageError::VolumeNotEmpty;
    let (deleted, _) = grid_request(
        &mut peer.wire,
        client.delete_bucket(&peer.ctx, "catalog", DeleteBucketOptions::default()),
        grid::HANDLER_DELETE_BUCKET,
        None,
        Err(nonempty),
    )
    .await;
    assert_eq!(deleted.unwrap_err().downcast_ref::<StorageError>(), Some(&nonempty));

    let missing = StorageError::DiskNotFound;
    let (healed, _) = grid_request(
        &mut peer.wire,
        client.heal_bucket(&peer.ctx, "catalog", HealOpts::default()),
        grid::HANDLER_HEAL_BUCKET,
        None,
        Err(missing),
    )
    .await;
    assert_eq!(healed.unwrap_err().downcast_ref::<StorageError>(), Some(&missing));
}

#[tokio::test]
async fn bucket_heal_returns_an_empty_result_when_the_grid_has_no_connection_for_a_new_node() {
    let peer = GridPeer::connect().await;
    let address = "http://new-node.example.test:9000";
    let endpoint = s3lite_types::cmd::new_endpoint(&format!("{address}/data")).unwrap();
    let pools = s3lite_types::cmd::EndpointServerPools(vec![s3lite_types::cmd::PoolEndpoints {
        endpoints: s3lite_types::cmd::Endpoints(vec![endpoint]),
        ..Default::default()
    }]);
    let mut nodes = pools.get_nodes();
    assert_eq!(nodes.len(), 1);
    let client = new_peer_s3_client(nodes.pop().unwrap(), Arc::new(ConnectedHost(peer.manager.clone())));
    let status = client
        .heal_bucket(&peer.ctx, "catalog", HealOpts::default())
        .await
        .unwrap();
    assert_eq!(status, s3lite_admin_types::HealResultItem::default());
}

#[tokio::test]
async fn bucket_metadata_notifications_keep_the_bucket_filter() {
    let mut peer = GridPeer::connect().await;
    let client = peer_client(&peer);
    let ctx = grid::Ctx::from(peer.ctx.to_token());
    notice(
        &mut peer.wire,
        client.load_bucket_metadata(&ctx, "catalog"),
        grid::HANDLER_LOAD_BUCKET_METADATA,
        &[(PEER_REST_BUCKET, "catalog")],
    )
    .await;
    notice(
        &mut peer.wire,
        client.delete_bucket_metadata(&ctx, "archive"),
        grid::HANDLER_DELETE_BUCKET_METADATA,
        &[(PEER_REST_BUCKET, "archive")],
    )
    .await;
}

#[tokio::test]
async fn notifications_report_a_grid_disconnect_after_the_peer_was_known() {
    let peer = GridPeer::connect().await;
    let client = peer_client(&peer);
    let ctx = grid::Ctx::from(peer.ctx.to_token());
    assert!(client.is_online());
    peer.manager.debug_msg(grid::DEBUG_SHUTDOWN, &[]);
    let errors = [
        client.load_bucket_metadata(&ctx, "catalog").await.unwrap_err(),
        client.delete_bucket_metadata(&ctx, "retired").await.unwrap_err(),
        client.load_policy(&ctx, "read-reports").await.unwrap_err(),
        client.delete_policy(&ctx, "read-reports").await.unwrap_err(),
        client
            .load_policy_mapping(&ctx, "reports-user", REG_USER, false)
            .await
            .unwrap_err(),
        client.delete_user(&ctx, "retired-key").await.unwrap_err(),
        client
            .load_user_by_access_key(&ctx, "active-key", false)
            .await
            .unwrap_err(),
        client.load_service_account(&ctx, "active-service").await.unwrap_err(),
        client
            .delete_service_account(&ctx, "retired-service")
            .await
            .unwrap_err(),
        client.reload_site_replication_config(&ctx).await.unwrap_err(),
        client.reload_pool_meta(&ctx).await.unwrap_err(),
        client.delete_upload_id(&ctx, "completed-upload").await.unwrap_err(),
        client.stop_rebalance(&ctx).await.unwrap_err(),
        client.load_rebalance_meta(&ctx, false).await.unwrap_err(),
        client.load_transition_tier_config(&ctx).await.unwrap_err(),
    ];
    for error in errors {
        assert_eq!(grid::is_remote_err(&error), Some((*grid::ERR_DISCONNECTED).clone()));
    }
}
