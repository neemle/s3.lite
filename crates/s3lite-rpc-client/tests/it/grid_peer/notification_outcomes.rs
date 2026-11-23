use crate::common::*;
use s3lite_rpc_client::cmd::*;
use s3lite_rpc_proto::cmd::*;
use s3lite_ctx::Ctx;
use s3lite_grid::internal::grid;
use s3lite_grid::internal::grid::{SingleHandler, TestGrid, setup_test_grid};
use s3lite_http::internal::rest;
use s3lite_rpc_client::env::internode_transport;
use s3lite_types::reloc::iam::STS_USER;
use std::future::Future;
use std::sync::{Arc, Mutex};
use crate::grid_peer::calls_carry::{gctx, pair, refuse_every_notification};

/// The outcomes of the first eight notification calls, in the order of the handlers.
async fn first_notification_outcomes(peer_rest_client: &PeerRESTClient, ctx: &grid::Ctx) -> Vec<anyhow::Result<()>> {
    vec![
        peer_rest_client.reload_pool_meta(ctx).await,
        peer_rest_client.stop_rebalance(ctx).await,
        peer_rest_client.load_transition_tier_config(ctx).await,
        peer_rest_client.load_rebalance_meta(ctx, false).await,
        peer_rest_client.delete_upload_id(ctx, "up").await,
        peer_rest_client.load_bucket_metadata(ctx, "b").await,
        peer_rest_client.delete_bucket_metadata(ctx, "b").await,
        peer_rest_client.delete_policy(ctx, "p").await,
    ]
}

/// The outcomes of the last eight notification calls, in the order of the handlers.
async fn last_notification_outcomes(peer_rest_client: &PeerRESTClient, ctx: &grid::Ctx) -> Vec<anyhow::Result<()>> {
    vec![
        peer_rest_client.load_policy(ctx, "p").await,
        peer_rest_client.load_policy_mapping(ctx, "u", STS_USER, true).await,
        peer_rest_client.delete_user(ctx, "u").await,
        peer_rest_client.delete_service_account(ctx, "u").await,
        peer_rest_client.load_user_by_access_key(ctx, "u", false).await,
        peer_rest_client.load_service_account(ctx, "u").await,
        peer_rest_client.load_group(ctx, "g").await,
        peer_rest_client.reload_site_replication_config(ctx).await,
    ]
}

/// Registers the signal and the restore-capability handlers on the far node; the first records the signals it got.
fn register_signal_and_restore(test_grid: &TestGrid) -> Arc<Mutex<Vec<String>>> {
    let signalled = Arc::new(Mutex::new(Vec::new()));
    let seen = signalled.clone();
    SIGNAL_SERVICE_RPC
        .register_handler(&test_grid.managers[1], Arc::new(move |mss: &mut grid::MSS| { seen.lock().unwrap().push(mss.get_value("sig")); (grid::new_no_payload(), None) }), &[])
        .unwrap();
    RESTORE_CAPABILITY_RPC
        .register_handler(&test_grid.managers[1], Arc::new(|mss: &mut grid::MSS| { let mut reply = grid::new_mss(); reply.set("echo", &mss.get_value("cap")); (reply, None) }), &[])
        .unwrap();
    signalled
}

/// The signal and the restore-capability calls of the other layers use the same typed handlers.
async fn assert_signal_and_restore_calls(test_grid: &TestGrid, ctx: &grid::Ctx) {
    let signalled = register_signal_and_restore(test_grid);
    let connection = test_grid.managers[0].connection(&test_grid.hosts[1]).unwrap();
    let mut request = grid::new_mss();
    request.set("sig", "reload");
    SIGNAL_SERVICE_RPC.call(ctx.clone(), as_requester(&Some(connection.clone())), request).await.unwrap();
    assert_eq!(*signalled.lock().unwrap(), vec!["reload".to_string()]);
    let mut request = grid::new_mss();
    request.set("cap", "x");
    assert_eq!(RESTORE_CAPABILITY_RPC.call(ctx.clone(), as_requester(&Some(connection)), request).await.unwrap().get_value("echo"), "x");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_notification_hands_on_the_refusal_of_the_peer() {
    let (test_grid, peer_rest_client) = pair().await;
    let ctx = gctx();
    refuse_every_notification(&test_grid);
    let mut outcomes = first_notification_outcomes(&peer_rest_client, &ctx).await;
    outcomes.extend(last_notification_outcomes(&peer_rest_client, &ctx).await);
    for outcome in outcomes {
        assert_eq!(grid::is_remote_err(&outcome.unwrap_err()), Some(grid::RemoteErr("peer says no".to_string())));
    }

    // the signal and the restore-capability calls of the other layers use the same typed handlers
    assert_signal_and_restore_calls(&test_grid, &ctx).await;
    test_grid.cleanup();
}
