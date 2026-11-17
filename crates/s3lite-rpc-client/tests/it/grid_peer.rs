//! `peerRESTClient` over the grid: the request keys of the notification calls (one typed handler per call), the
//! lenient answers without a connection, and the typed answers of the info calls.
use crate::common::*;
use s3lite_ctx::Ctx;
use s3lite_grid::internal::grid::{self, SetupTestGrid, SingleHandler, TestGrid};
use s3lite_http::internal::rest;
use s3lite_rpc_client::cmd::*;
use s3lite_rpc_client::env::internodeTransport;
use s3lite_rpc_proto::cmd::*;
use s3lite_types::reloc::iam::stsUser;
use std::future::Future;
use std::sync::{Arc, Mutex};

fn peer_with(conn: Option<Arc<grid::Connection>>) -> peerRESTClient {
    env();
    let url = url::Url::parse("http://127.0.0.1:9/peer-test").unwrap();
    peerRESTClient {
        host: s3lite_kernel::domain::kernel::net::MustParseHost("127.0.0.1:9"),
        restClient: Arc::new(rest::NewClient(&url, internodeTransport(&**env()), None)),
        gridHost: "http://127.0.0.1:9".into(),
        gridConn: Box::new(move || conn.clone()),
    }
}

async fn pair() -> (TestGrid, peerRESTClient) {
    env();
    let g = SetupTestGrid(2).await.unwrap();
    let conn = g.Managers[0].Connection(&g.Hosts[1]).unwrap();
    conn.WaitForConnect(Ctx::background()).await.unwrap();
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
        (grid::NewNoPayload(), None)
    });
    h.Register(&g.Managers[1], handle, &[]).unwrap();

    call.await.unwrap();

    let got = log.lock().unwrap();
    assert_eq!(got.len(), 1, "one call is one request");
    let keys = got[0].0.as_ref().map_or(0, std::collections::HashMap::len);
    assert_eq!(keys, want.len(), "no key beyond {want:?}: {:?}", got[0].0);
    for (k, v) in want {
        assert_eq!(got[0].Get(k), *v, "key {k}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn bucket_metadata_calls_carry_the_bucket() {
    let (g, c) = pair().await;
    let ctx = gctx();
    sends(
        &g,
        &loadBucketMetadataRPC,
        c.LoadBucketMetadata(&ctx, "photos"),
        &[(peerRESTBucket, "photos")],
    )
    .await;
    sends(
        &g,
        &deleteBucketMetadataRPC,
        c.DeleteBucketMetadata(&ctx, "photos"),
        &[(peerRESTBucket, "photos")],
    )
    .await;
    g.Cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn policy_calls_carry_the_policy_name_and_the_mapping_call_its_user_type_and_group_flag() {
    let (g, c) = pair().await;
    let ctx = gctx();
    sends(
        &g,
        &loadPolicyRPC,
        c.LoadPolicy(&ctx, "readonly"),
        &[(peerRESTPolicy, "readonly")],
    )
    .await;
    sends(
        &g,
        &deletePolicyRPC,
        c.DeletePolicy(&ctx, "readonly"),
        &[(peerRESTPolicy, "readonly")],
    )
    .await;
    let want = [
        (peerRESTUserOrGroup, "alice"),
        (peerRESTUserType, "1"),
        (peerRESTIsGroup, "false"),
    ];
    sends(
        &g,
        &loadPolicyMappingRPC,
        c.LoadPolicyMapping(&ctx, "alice", stsUser, false),
        &want,
    )
    .await;
    g.Cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn user_calls_carry_the_access_key_and_the_temporary_flag() {
    let (g, c) = pair().await;
    let ctx = gctx();
    sends(
        &g,
        &deleteUserRPC,
        c.DeleteUser(&ctx, "alice"),
        &[(peerRESTUser, "alice")],
    )
    .await;
    sends(
        &g,
        &deleteSvcActRPC,
        c.DeleteServiceAccount(&ctx, "svc1"),
        &[(peerRESTUser, "svc1")],
    )
    .await;
    sends(
        &g,
        &loadSvcActRPC,
        c.LoadServiceAccount(&ctx, "svc1"),
        &[(peerRESTUser, "svc1")],
    )
    .await;
    let want = [(peerRESTUser, "alice"), (peerRESTUserTemp, "true")];
    sends(&g, &loadUserRPC, c.LoadUser(&ctx, "alice", true), &want).await;
    sends(
        &g,
        &loadGroupRPC,
        c.LoadGroup(&ctx, "admins"),
        &[(peerRESTGroup, "admins")],
    )
    .await;
    g.Cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cluster_state_calls_carry_their_flags_or_nothing() {
    let (g, c) = pair().await;
    let ctx = gctx();
    sends(&g, &reloadPoolMetaRPC, c.ReloadPoolMeta(&ctx), &[]).await;
    sends(&g, &stopRebalanceRPC, c.StopRebalance(&ctx), &[]).await;
    sends(&g, &loadTransitionTierConfigRPC, c.LoadTransitionTierConfig(&ctx), &[]).await;
    sends(
        &g,
        &loadRebalanceMetaRPC,
        c.LoadRebalanceMeta(&ctx, true),
        &[(peerRESTStartRebalance, "true")],
    )
    .await;
    sends(
        &g,
        &cleanupUploadIDCacheMetaRPC,
        c.DeleteUploadID(&ctx, "up-1"),
        &[(peerRESTUploadID, "up-1")],
    )
    .await;
    g.Cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_remote_error_text_is_returned_as_the_error_of_the_call() {
    let (g, c) = pair().await;
    loadUserRPC
        .Register(
            &g.Managers[1],
            Arc::new(|_| (grid::NewNoPayload(), Some(grid::RemoteErr("no such user".into())))),
            &[],
        )
        .unwrap();

    let err = c.LoadUser(&gctx(), "ghost", false).await.unwrap_err();

    assert_eq!(err.to_string(), "no such user");
    g.Cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_peer_is_online_when_either_the_rest_client_or_the_grid_connection_is() {
    let (g, c) = pair().await;
    let conn = (c.gridConn)().expect("the pair has a connection");
    assert!(c.IsOnline(), "the grid link is up");

    g.Managers[1].debugMsg(grid::debugShutdown, &[]);
    eventually("the grid link to drop", 20, || conn.State() != grid::StateConnected).await;

    assert!(c.restClient.IsOnline(), "nothing failed on the REST side");
    assert!(c.IsOnline(), "so the peer still counts as online (REST or grid)");
    g.Cleanup();
}

#[tokio::test]
async fn without_a_connection_the_state_changing_calls_do_nothing_and_succeed() {
    let c = peer_with(None);
    let ctx = gctx();

    assert!(!c.IsOnline());
    c.DeleteBucketMetadata(&ctx, "b")
        .await
        .expect("this handler ignores a missing connection");
    c.ReloadPoolMeta(&ctx).await.unwrap();
    c.LoadTransitionTierConfig(&ctx).await.unwrap();
}
