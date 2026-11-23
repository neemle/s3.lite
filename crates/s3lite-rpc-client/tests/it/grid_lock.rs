//! `lockRESTClient` over the grid: the answer codes of the lock server and the connection states.
use crate::common::{env, eventually};
use s3lite_ctx::Ctx;
use s3lite_dsync::{LockArgs, LockResp, NetLocker};
use s3lite_grid::internal::grid::{self, setup_test_grid, TestGrid};
use s3lite_ports::ports::locking::RWLocker;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_rpc_client::cmd::lock_rest_client;
use s3lite_rpc_client::cmd::lock_rest_client::{
    LOCK_RPCR_LOCK, LOCK_RPCR_UNLOCK, LOCK_RPC_LOCK, LOCK_RPC_REFRESH, LOCK_RPC_UNLOCK,
    LockRESTClient,
};
use s3lite_types::cmd::HTTPRangeSpecMethods;
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::Type as _;
use s3lite_rpc_proto::cmd::LockError;
use std::sync::{Arc, Mutex};
use tokio_util::sync::CancellationToken;

async fn pair() -> (TestGrid, LockRESTClient) {
    env();
    let test_setup_test_grid = setup_test_grid(2).await.unwrap();
    let conn = test_setup_test_grid.managers[0].connection(&test_setup_test_grid.hosts[1]);
    conn.as_ref().unwrap().wait_for_connect(Ctx::background()).await.unwrap();
    (test_setup_test_grid, LockRESTClient { connection: conn })
}

fn args() -> LockArgs {
    LockArgs {
        uid: "uid-1".into(),
        resources: vec!["bucket/obj".into()],
        owner: "node-a".into(),
        source: "test".into(),
        quorum: Some(2),
    }
}

fn answer(code: u8, text: &str) -> Arc<dyn Fn(&mut LockArgs) -> (LockResp, Option<grid::RemoteErr>) + Send + Sync> {
    let text = text.to_string();
    Arc::new(move |_| {
        (
            LockResp {
                code: code,
                err: text.clone(),
            },
            None,
        )
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_lock_arguments_reach_the_server_unchanged_and_ok_means_granted() {
    let (peer_grid, lock_rest_client) = pair().await;
    let got = Arc::new(Mutex::new(Vec::<LockArgs>::new()));
    let seen = got.clone();
    LOCK_RPC_LOCK
        .register_handler(
            &peer_grid.managers[1],
            Arc::new(move |lock_args: &mut LockArgs| {
                seen.lock().unwrap().push(lock_args.clone());
                (
                    LockResp {
                        code: s3lite_dsync::RESP_OK,
                        err: String::new(),
                    },
                    None,
                )
            }),
            &[],
        )
        .unwrap();

    let granted = lock_rest_client.lock_exclusive(CancellationToken::new(), args()).await.unwrap();

    assert!(granted);
    let seen = got.lock().unwrap();
    assert_eq!(seen.len(), 1);
    let lock_args = &seen[0];
    assert_eq!(
        (lock_args.uid.as_str(), lock_args.owner.as_str(), lock_args.source.as_str(), lock_args.quorum),
        ("uid-1", "node-a", "test", Some(2))
    );
    assert_eq!(lock_args.resources, vec!["bucket/obj".to_string()]);
    peer_grid.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn conflict_and_not_found_are_a_plain_false_not_an_error() {
    let (peer_grid, lock_rest_client) = pair().await;
    LOCK_RPCR_LOCK
        .register_handler(&peer_grid.managers[1], answer(s3lite_dsync::RESP_LOCK_CONFLICT, ""), &[])
        .unwrap();
    LOCK_RPCR_UNLOCK
        .register_handler(&peer_grid.managers[1], answer(s3lite_dsync::RESP_LOCK_NOT_FOUND, ""), &[])
        .unwrap();

    assert!(
        !lock_rest_client.r_lock(CancellationToken::new(), args()).await.unwrap(),
        "someone else holds it"
    );
    assert!(
        !lock_rest_client.r_unlock(CancellationToken::new(), args()).await.unwrap(),
        "the lock is already gone"
    );
    peer_grid.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_lock_server_that_has_not_started_is_the_typed_not_initialized_error() {
    let (peer_grid, lock_rest_client) = pair().await;
    LOCK_RPC_REFRESH
        .register_handler(&peer_grid.managers[1], answer(s3lite_dsync::RESP_LOCK_NOT_INITIALIZED, ""), &[])
        .unwrap();

    let error = lock_rest_client.refresh(CancellationToken::new(), args()).await.unwrap_err();

    assert_eq!(
        s3lite_errkit::find::<_, LockError>(&error),
        Some(&LockError::NotInitialized),
        "{error:?}"
    );
    peer_grid.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn any_other_code_carries_the_server_text_as_the_error() {
    let (peer_grid, lock_rest_client) = pair().await;
    LOCK_RPC_UNLOCK
        .register_handler(&peer_grid.managers[1], answer(s3lite_dsync::RESP_ERR, "disk exploded"), &[])
        .unwrap();

    let error = lock_rest_client.unlock_exclusive(CancellationToken::new(), args()).await.unwrap_err();

    assert_eq!(error.to_string(), "disk exploded");
    peer_grid.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_peer_without_the_handler_fails_the_call() {
    let (peer_grid, lock_rest_client) = pair().await;

    let error = lock_rest_client.force_unlock(CancellationToken::new(), args()).await.unwrap_err();

    assert!(error.to_string().contains("Invalid Handler for type"), "{error}");
    peer_grid.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_net_locker_view_delegates_and_reports_the_remote_and_its_state() {
    let (peer_grid, lock_rest_client) = pair().await;
    LOCK_RPC_LOCK
        .register_handler(&peer_grid.managers[1], answer(s3lite_dsync::RESP_OK, ""), &[])
        .unwrap();
    let locker: Arc<dyn NetLocker> = Arc::new(lock_rest_client);

    assert!(locker.lock_exclusive(CancellationToken::new(), args()).await.unwrap());
    assert!(locker.is_online());
    assert!(!locker.is_local());
    assert_eq!(locker.string(), peer_grid.hosts[1]);
    assert!(locker.close().is_ok());

    peer_grid.managers[1].debug_msg(grid::DEBUG_SHUTDOWN, &[]);
    eventually("the lock grid link to drop", 20, || !locker.is_online()).await;
    peer_grid.cleanup();
}
