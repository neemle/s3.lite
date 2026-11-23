//! `peerRESTClient` over the grid: the request keys of the notification calls (one typed handler per call), the
//! lenient answers without a connection, and the typed answers of the info calls.
use crate::common::{env, eventually, handle};
use s3lite_ctx::Ctx;
use s3lite_grid::internal::grid::{self, setup_test_grid, SingleHandler, TestGrid};
use s3lite_http::internal::rest;
use anyhow::anyhow;
use s3lite_ports::cmd::iam_cache::IamMappingLoader;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_rpc_client::cmd::peer_rest_client;
use s3lite_rpc_client::cmd::peer_rest_client::{
    CLEANUP_UPLOAD_ID_CACHE_META_RPC, DELETE_BUCKET_METADATA_RPC, DELETE_POLICY_RPC,
    DELETE_SVC_ACT_RPC, DELETE_USER_RPC, LOAD_BUCKET_METADATA_RPC, LOAD_GROUP_RPC,
    LOAD_POLICY_MAPPING_RPC, LOAD_POLICY_RPC, LOAD_REBALANCE_META_RPC, LOAD_SVC_ACT_RPC,
    LOAD_TRANSITION_TIER_CONFIG_RPC, LOAD_USER_RPC, PeerRESTClient, RELOAD_POOL_META_RPC,
    RELOAD_SITE_REPLICATION_CONFIG_RPC, RESTORE_CAPABILITY_RPC, SIGNAL_SERVICE_RPC,
    STOP_REBALANCE_RPC, as_requester,
};
use s3lite_rpc_proto::cmd::{
    PEER_REST_BUCKET, PEER_REST_GROUP, PEER_REST_IS_GROUP, PEER_REST_POLICY,
    PEER_REST_START_REBALANCE, PEER_REST_UPLOAD_ID, PEER_REST_USER, PEER_REST_USER_OR_GROUP,
    PEER_REST_USER_TEMP, PEER_REST_USER_TYPE,
};
use s3lite_types::cmd::endpoint::url;
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::Type as _;
use s3lite_rpc_client::env::internode_transport;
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
    let test_setup_test_grid = setup_test_grid(2).await.unwrap();
    let conn = test_setup_test_grid.managers[0].connection(&test_setup_test_grid.hosts[1]).unwrap();
    conn.wait_for_connect(Ctx::background()).await.unwrap();
    (test_setup_test_grid, peer_with(Some(conn)))
}

fn gctx() -> grid::Ctx {
    grid::Ctx::from(Ctx::background().to_token())
}

/// Registers `h` on the far node, runs `call`, and requires the handler to have seen exactly the `want` keys.
async fn sends(
    peer_grid: &TestGrid,
    single_handler: &SingleHandler<grid::MSS, grid::NoPayload>,
    call: impl Future<Output = anyhow::Result<()>>,
    want: &[(&str, &str)],
) {
    let log = Arc::new(Mutex::new(Vec::<grid::MSS>::new()));
    let seen = log.clone();
    let handle = Arc::new(move |mss: &mut grid::MSS| {
        seen.lock().unwrap().push(mss.clone());
        (grid::new_no_payload(), None)
    });
    single_handler.register_handler(&peer_grid.managers[1], handle, &[]).unwrap();

    call.await.unwrap();

    let got = log.lock().unwrap();
    assert_eq!(got.len(), 1, "one call is one request");
    let keys = got[0].0.as_ref().map_or(0, std::collections::HashMap::len);
    assert_eq!(keys, want.len(), "no key beyond {want:?}: {:?}", got[0].0);
    for (k, expected) in want {
        assert_eq!(got[0].get_value(k), *expected, "key {k}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn bucket_metadata_calls_carry_the_bucket() {
    let (peer_grid, peer_rest_client) = pair().await;
    let ctx = gctx();
    sends(
        &peer_grid,
        &LOAD_BUCKET_METADATA_RPC,
        peer_rest_client.load_bucket_metadata(&ctx, "photos"),
        &[(PEER_REST_BUCKET, "photos")],
    )
    .await;
    sends(
        &peer_grid,
        &DELETE_BUCKET_METADATA_RPC,
        peer_rest_client.delete_bucket_metadata(&ctx, "photos"),
        &[(PEER_REST_BUCKET, "photos")],
    )
    .await;
    peer_grid.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn policy_calls_carry_the_policy_name_and_the_mapping_call_its_user_type_and_group_flag() {
    let (peer_grid, peer_rest_client) = pair().await;
    let ctx = gctx();
    sends(
        &peer_grid,
        &LOAD_POLICY_RPC,
        peer_rest_client.load_policy(&ctx, "readonly"),
        &[(PEER_REST_POLICY, "readonly")],
    )
    .await;
    sends(
        &peer_grid,
        &DELETE_POLICY_RPC,
        peer_rest_client.delete_policy(&ctx, "readonly"),
        &[(PEER_REST_POLICY, "readonly")],
    )
    .await;
    let want = [
        (PEER_REST_USER_OR_GROUP, "alice"),
        (PEER_REST_USER_TYPE, "1"),
        (PEER_REST_IS_GROUP, "false"),
    ];
    sends(
        &peer_grid,
        &LOAD_POLICY_MAPPING_RPC,
        peer_rest_client.load_policy_mapping(&ctx, "alice", STS_USER, false),
        &want,
    )
    .await;
    peer_grid.cleanup();
}

/// The two service-account calls: both carry the account name under the user key.
async fn assert_service_account_calls(peer_grid: &TestGrid, peer_rest_client: &PeerRESTClient, ctx: &grid::Ctx) {
    sends(
        peer_grid,
        &DELETE_SVC_ACT_RPC,
        peer_rest_client.delete_service_account(ctx, "svc1"),
        &[(PEER_REST_USER, "svc1")],
    )
    .await;
    sends(
        peer_grid,
        &LOAD_SVC_ACT_RPC,
        peer_rest_client.load_service_account(ctx, "svc1"),
        &[(PEER_REST_USER, "svc1")],
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn user_calls_carry_the_access_key_and_the_temporary_flag() {
    let (peer_grid, peer_rest_client) = pair().await;
    let ctx = gctx();
    sends(
        &peer_grid,
        &DELETE_USER_RPC,
        peer_rest_client.delete_user(&ctx, "alice"),
        &[(PEER_REST_USER, "alice")],
    )
    .await;
    assert_service_account_calls(&peer_grid, &peer_rest_client, &ctx).await;
    let want = [(PEER_REST_USER, "alice"), (PEER_REST_USER_TEMP, "true")];
    sends(&peer_grid, &LOAD_USER_RPC, peer_rest_client.load_user_by_access_key(&ctx, "alice", true), &want).await;
    sends(
        &peer_grid,
        &LOAD_GROUP_RPC,
        peer_rest_client.load_group(&ctx, "admins"),
        &[(PEER_REST_GROUP, "admins")],
    )
    .await;
    peer_grid.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cluster_state_calls_carry_their_flags_or_nothing() {
    let (peer_grid, peer_rest_client) = pair().await;
    let ctx = gctx();
    sends(&peer_grid, &RELOAD_POOL_META_RPC, peer_rest_client.reload_pool_meta(&ctx), &[]).await;
    sends(&peer_grid, &STOP_REBALANCE_RPC, peer_rest_client.stop_rebalance(&ctx), &[]).await;
    sends(&peer_grid, &LOAD_TRANSITION_TIER_CONFIG_RPC, peer_rest_client.load_transition_tier_config(&ctx), &[]).await;
    sends(
        &peer_grid,
        &LOAD_REBALANCE_META_RPC,
        peer_rest_client.load_rebalance_meta(&ctx, true),
        &[(PEER_REST_START_REBALANCE, "true")],
    )
    .await;
    sends(
        &peer_grid,
        &CLEANUP_UPLOAD_ID_CACHE_META_RPC,
        peer_rest_client.delete_upload_id(&ctx, "up-1"),
        &[(PEER_REST_UPLOAD_ID, "up-1")],
    )
    .await;
    peer_grid.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_remote_error_text_is_returned_as_the_error_of_the_call() {
    let (peer_grid, peer_rest_client) = pair().await;
    LOAD_USER_RPC
        .register_handler(
            &peer_grid.managers[1],
            Arc::new(|_| (grid::new_no_payload(), Some(grid::RemoteErr("no such user".into())))),
            &[],
        )
        .unwrap();

    let error = peer_rest_client.load_user_by_access_key(&gctx(), "ghost", false).await.unwrap_err();

    assert_eq!(error.to_string(), "no such user");
    peer_grid.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_peer_is_online_when_either_the_rest_client_or_the_grid_connection_is() {
    let (peer_grid, peer_rest_client) = pair().await;
    let connection = (peer_rest_client.grid_conn)().expect("the pair has a connection");
    assert!(peer_rest_client.is_online(), "the grid link is up");

    peer_grid.managers[1].debug_msg(grid::DEBUG_SHUTDOWN, &[]);
    eventually("the grid link to drop", 20, || connection.state() != grid::STATE_CONNECTED).await;

    assert!(peer_rest_client.rest_client.is_online(), "nothing failed on the REST side");
    assert!(peer_rest_client.is_online(), "so the peer still counts as online (REST or grid)");
    peer_grid.cleanup();
}

#[tokio::test]
async fn without_a_connection_the_state_changing_calls_do_nothing_and_succeed() {
    let peer_rest_client = peer_with(None);
    let ctx = gctx();

    assert!(!peer_rest_client.is_online());
    peer_rest_client.delete_bucket_metadata(&ctx, "b")
        .await
        .expect("this handler ignores a missing connection");
    peer_rest_client.reload_pool_meta(&ctx).await.unwrap();
    peer_rest_client.load_transition_tier_config(&ctx).await.unwrap();
}

/// Registers a handler on the far node that answers every call with the error "peer says no".
fn refuses(test_grid: &TestGrid, handler: &SingleHandler<grid::MSS, grid::NoPayload>) {
    handler
        .register_handler(&test_grid.managers[1], Arc::new(|_: &mut grid::MSS| (grid::new_no_payload(), Some(grid::RemoteErr("peer says no".to_string())))), &[])
        .unwrap();
}

/// Registers the refusal on the far node for every notification handler.
fn refuse_every_notification(test_grid: &TestGrid) {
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
        refuses(test_grid, handler);
    }
}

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
