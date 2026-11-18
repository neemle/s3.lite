//! `peerRESTClient` over the grid: the request keys of the notification calls (one typed handler per call), the
//! lenient answers without a connection, and the typed answers of the info calls.
use crate::common::*;
use s3lite_ctx::Ctx;
use s3lite_grid::internal::grid::{self, setup_test_grid, SingleHandler, TestGrid};
use s3lite_http::internal::rest;
use s3lite_rpc_client::cmd::*;
use s3lite_rpc_client::env::internode_transport;
use s3lite_rpc_proto::cmd::*;
use s3lite_types::reloc::iam::STS_USER;
use std::future::Future;
use std::sync::{Arc, Mutex};

fn peer_with(conn: Option<Arc<grid::Connection>>) -> PeerRESTClient {
    env();
    let url = url::Url::parse("http://127.0.0.1:9/peer-test").unwrap();
    PeerRESTClient {
        host: s3lite_kernel::domain::kernel::net::must_parse_host("127.0.0.1:9"),
        rest_client: Arc::new(rest::new_client(&url, internode_transport(&**env()), None)),
        grid_host: "http://127.0.0.1:9".into(),
        grid_conn: Box::new(move || conn.clone()),
    }
}

async fn pair() -> (TestGrid, PeerRESTClient) {
    env();
    let g = setup_test_grid(2).await.unwrap();
    let conn = g.managers[0].connection(&g.hosts[1]).unwrap();
    conn.wait_for_connect(Ctx::background()).await.unwrap();
    (g, peer_with(Some(conn)))
}

fn gctx() -> grid::Ctx {
    grid::Ctx::from(Ctx::background().to_token())
}

/// Registers `h` on the far node, runs `call`, and requires the handler to have seen exactly the `want` keys.
async fn sends(
    g: &TestGrid,
    h: &SingleHandler<grid::MSS, grid::NoPayload>,
    call: impl Future<Output = anyhow::Result<()>>,
    want: &[(&str, &str)],
) {
    let log = Arc::new(Mutex::new(Vec::<grid::MSS>::new()));
    let seen = log.clone();
    let handle = Arc::new(move |m: &mut grid::MSS| {
        seen.lock().unwrap().push(m.clone());
        (grid::new_no_payload(), None)
    });
    h.register_handler(&g.managers[1], handle, &[]).unwrap();

    call.await.unwrap();

    let got = log.lock().unwrap();
    assert_eq!(got.len(), 1, "one call is one request");
    let keys = got[0].0.as_ref().map_or(0, std::collections::HashMap::len);
    assert_eq!(keys, want.len(), "no key beyond {want:?}: {:?}", got[0].0);
    for (k, v) in want {
        assert_eq!(got[0].get_value(k), *v, "key {k}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn bucket_metadata_calls_carry_the_bucket() {
    let (g, c) = pair().await;
    let ctx = gctx();
    sends(
        &g,
        &LOAD_BUCKET_METADATA_RPC,
        c.load_bucket_metadata(&ctx, "photos"),
        &[(PEER_REST_BUCKET, "photos")],
    )
    .await;
    sends(
        &g,
        &DELETE_BUCKET_METADATA_RPC,
        c.delete_bucket_metadata(&ctx, "photos"),
        &[(PEER_REST_BUCKET, "photos")],
    )
    .await;
    g.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn policy_calls_carry_the_policy_name_and_the_mapping_call_its_user_type_and_group_flag() {
    let (g, c) = pair().await;
    let ctx = gctx();
    sends(
        &g,
        &LOAD_POLICY_RPC,
        c.load_policy(&ctx, "readonly"),
        &[(PEER_REST_POLICY, "readonly")],
    )
    .await;
    sends(
        &g,
        &DELETE_POLICY_RPC,
        c.delete_policy(&ctx, "readonly"),
        &[(PEER_REST_POLICY, "readonly")],
    )
    .await;
    let want = [
        (PEER_REST_USER_OR_GROUP, "alice"),
        (PEER_REST_USER_TYPE, "1"),
        (PEER_REST_IS_GROUP, "false"),
    ];
    sends(
        &g,
        &LOAD_POLICY_MAPPING_RPC,
        c.load_policy_mapping(&ctx, "alice", STS_USER, false),
        &want,
    )
    .await;
    g.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn user_calls_carry_the_access_key_and_the_temporary_flag() {
    let (g, c) = pair().await;
    let ctx = gctx();
    sends(
        &g,
        &DELETE_USER_RPC,
        c.delete_user(&ctx, "alice"),
        &[(PEER_REST_USER, "alice")],
    )
    .await;
    sends(
        &g,
        &DELETE_SVC_ACT_RPC,
        c.delete_service_account(&ctx, "svc1"),
        &[(PEER_REST_USER, "svc1")],
    )
    .await;
    sends(
        &g,
        &LOAD_SVC_ACT_RPC,
        c.load_service_account(&ctx, "svc1"),
        &[(PEER_REST_USER, "svc1")],
    )
    .await;
    let want = [(PEER_REST_USER, "alice"), (PEER_REST_USER_TEMP, "true")];
    sends(&g, &LOAD_USER_RPC, c.load_user_by_access_key(&ctx, "alice", true), &want).await;
    sends(
        &g,
        &LOAD_GROUP_RPC,
        c.load_group(&ctx, "admins"),
        &[(PEER_REST_GROUP, "admins")],
    )
    .await;
    g.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cluster_state_calls_carry_their_flags_or_nothing() {
    let (g, c) = pair().await;
    let ctx = gctx();
    sends(&g, &RELOAD_POOL_META_RPC, c.reload_pool_meta(&ctx), &[]).await;
    sends(&g, &STOP_REBALANCE_RPC, c.stop_rebalance(&ctx), &[]).await;
    sends(&g, &LOAD_TRANSITION_TIER_CONFIG_RPC, c.load_transition_tier_config(&ctx), &[]).await;
    sends(
        &g,
        &LOAD_REBALANCE_META_RPC,
        c.load_rebalance_meta(&ctx, true),
        &[(PEER_REST_START_REBALANCE, "true")],
    )
    .await;
    sends(
        &g,
        &CLEANUP_UPLOAD_ID_CACHE_META_RPC,
        c.delete_upload_id(&ctx, "up-1"),
        &[(PEER_REST_UPLOAD_ID, "up-1")],
    )
    .await;
    g.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_remote_error_text_is_returned_as_the_error_of_the_call() {
    let (g, c) = pair().await;
    LOAD_USER_RPC
        .register_handler(
            &g.managers[1],
            Arc::new(|_| (grid::new_no_payload(), Some(grid::RemoteErr("no such user".into())))),
            &[],
        )
        .unwrap();

    let error = c.load_user_by_access_key(&gctx(), "ghost", false).await.unwrap_err();

    assert_eq!(error.to_string(), "no such user");
    g.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_peer_is_online_when_either_the_rest_client_or_the_grid_connection_is() {
    let (g, c) = pair().await;
    let connection = (c.grid_conn)().expect("the pair has a connection");
    assert!(c.is_online(), "the grid link is up");

    g.managers[1].debug_msg(grid::DEBUG_SHUTDOWN, &[]);
    eventually("the grid link to drop", 20, || connection.state() != grid::STATE_CONNECTED).await;

    assert!(c.rest_client.is_online(), "nothing failed on the REST side");
    assert!(c.is_online(), "so the peer still counts as online (REST or grid)");
    g.cleanup();
}

#[tokio::test]
async fn without_a_connection_the_state_changing_calls_do_nothing_and_succeed() {
    let c = peer_with(None);
    let ctx = gctx();

    assert!(!c.is_online());
    c.delete_bucket_metadata(&ctx, "b")
        .await
        .expect("this handler ignores a missing connection");
    c.reload_pool_meta(&ctx).await.unwrap();
    c.load_transition_tier_config(&ctx).await.unwrap();
}

/// Registers a handler on the far node that answers every call with the error "peer says no".
fn refuses(g: &TestGrid, handler: &SingleHandler<grid::MSS, grid::NoPayload>) {
    handler
        .register_handler(&g.managers[1], Arc::new(|_: &mut grid::MSS| (grid::new_no_payload(), Some(grid::RemoteErr("peer says no".to_string())))), &[])
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_notification_hands_on_the_refusal_of_the_peer() {
    let (g, c) = pair().await;
    let ctx = gctx();
    for handler in [
        &*RELOAD_POOL_META_RPC,
        &*STOP_REBALANCE_RPC,
        &*LOAD_TRANSITION_TIER_CONFIG_RPC,
        &*LOAD_REBALANCE_META_RPC,
        &*CLEANUP_UPLOAD_ID_CACHE_META_RPC,
        &*LOAD_BUCKET_METADATA_RPC,
        &*DELETE_BUCKET_METADATA_RPC,
        &*DELETE_POLICY_RPC,
        &*LOAD_POLICY_RPC,
        &*LOAD_POLICY_MAPPING_RPC,
        &*DELETE_USER_RPC,
        &*DELETE_SVC_ACT_RPC,
        &*LOAD_USER_RPC,
        &*LOAD_SVC_ACT_RPC,
        &*LOAD_GROUP_RPC,
        &*RELOAD_SITE_REPLICATION_CONFIG_RPC,
    ] {
        refuses(&g, handler);
    }
    let outcomes = vec![
        c.reload_pool_meta(&ctx).await,
        c.stop_rebalance(&ctx).await,
        c.load_transition_tier_config(&ctx).await,
        c.load_rebalance_meta(&ctx, false).await,
        c.delete_upload_id(&ctx, "up").await,
        c.load_bucket_metadata(&ctx, "b").await,
        c.delete_bucket_metadata(&ctx, "b").await,
        c.delete_policy(&ctx, "p").await,
        c.load_policy(&ctx, "p").await,
        c.load_policy_mapping(&ctx, "u", STS_USER, true).await,
        c.delete_user(&ctx, "u").await,
        c.delete_service_account(&ctx, "u").await,
        c.load_user_by_access_key(&ctx, "u", false).await,
        c.load_service_account(&ctx, "u").await,
        c.load_group(&ctx, "g").await,
        c.reload_site_replication_config(&ctx).await,
    ];
    for outcome in outcomes {
        assert_eq!(grid::is_remote_err(&outcome.unwrap_err()), Some(grid::RemoteErr("peer says no".to_string())));
    }

    // the signal and the restore-capability calls of the other layers use the same typed handlers
    let signalled = Arc::new(Mutex::new(Vec::new()));
    let seen = signalled.clone();
    SIGNAL_SERVICE_RPC
        .register_handler(&g.managers[1], Arc::new(move |m: &mut grid::MSS| { seen.lock().unwrap().push(m.get_value("sig")); (grid::new_no_payload(), None) }), &[])
        .unwrap();
    RESTORE_CAPABILITY_RPC
        .register_handler(&g.managers[1], Arc::new(|m: &mut grid::MSS| { let mut reply = grid::new_mss(); reply.set("echo", &m.get_value("cap")); (reply, None) }), &[])
        .unwrap();
    let connection = g.managers[0].connection(&g.hosts[1]).unwrap();
    let mut request = grid::new_mss();
    request.set("sig", "reload");
    SIGNAL_SERVICE_RPC.call(ctx.clone(), as_requester(&Some(connection.clone())), request).await.unwrap();
    assert_eq!(*signalled.lock().unwrap(), vec!["reload".to_string()]);
    let mut request = grid::new_mss();
    request.set("cap", "x");
    assert_eq!(RESTORE_CAPABILITY_RPC.call(ctx, as_requester(&Some(connection)), request).await.unwrap().get_value("echo"), "x");
    g.cleanup();
}
