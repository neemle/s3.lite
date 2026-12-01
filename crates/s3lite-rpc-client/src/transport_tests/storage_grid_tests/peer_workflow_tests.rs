use std::future::Future;
use std::sync::Arc;

use s3lite_admin_types::HealOpts;
use s3lite_grid::internal::grid::{self, HandlerID};
use s3lite_ports::cmd::object_api_interface::{DeleteBucketOptions, MakeBucketOptions};
use s3lite_rpc_proto::cmd::peer_s3_common::{
    PEER_S3_BUCKET, PEER_S3_BUCKET_DELETED, PEER_S3_BUCKET_DRY_RUN, PEER_S3_BUCKET_FORCE_CREATE,
    PEER_S3_BUCKET_FORCE_DELETE,
};
use s3lite_rpc_proto::cmd::{
    PEER_REST_BUCKET, PEER_REST_START_REBALANCE, PEER_REST_UPLOAD_ID, PEER_REST_USER, PEER_REST_USER_TEMP,
};
use s3lite_types::cmd::bucket_options::BucketOptions;
use s3lite_types::cmd::endpoint::Node;
use s3lite_types::cmd::{BucketInfo, StorageError, VolInfo};
use s3lite_types::reloc::iam::REG_USER;
use serde_json::json;
use tokio::io::DuplexStream;

use super::peer_grid_tests::{ConnectedHost, diagnostic, peer_client};
use super::{GridPeer, grid_request};
use crate::cmd::new_peer_s3_client;

fn fields(request: &[u8]) -> grid::MSS {
    let mut fields = grid::new_mss();
    assert!(fields.unmarshal_msg(request).unwrap().is_empty());
    fields
}

async fn notice(
    wire: &mut DuplexStream,
    call: impl Future<Output = anyhow::Result<()>>,
    handler: HandlerID,
    arguments: &[(&str, &str)],
) {
    let (result, request) = grid_request(wire, call, handler, None, Ok(Vec::new())).await;
    result.unwrap();
    let fields = fields(&request);
    for (name, value) in arguments {
        assert_eq!(fields.get_value(name), *value, "handler {handler:?}, {name}");
    }
}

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
