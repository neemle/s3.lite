//! `lockRESTClient` over the grid: the answer codes of the lock server and the connection states.
use crate::common::*;
use s3lite_ctx::Ctx;
use s3lite_dsync::{LockArgs, LockResp, NetLocker};
use s3lite_grid::internal::grid::{self, setup_test_grid, TestGrid};
use s3lite_rpc_client::cmd::*;
use s3lite_rpc_proto::cmd::LockError;
use std::sync::{Arc, Mutex};
use tokio_util::sync::CancellationToken;

async fn pair() -> (TestGrid, LockRESTClient) {
    env();
    let g = setup_test_grid(2).await.unwrap();
    let conn = g.managers[0].connection(&g.hosts[1]);
    conn.as_ref().unwrap().wait_for_connect(Ctx::background()).await.unwrap();
    (g, LockRESTClient { connection: conn })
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
    let (g, c) = pair().await;
    let got = Arc::new(Mutex::new(Vec::<LockArgs>::new()));
    let seen = got.clone();
    LOCK_RPC_LOCK
        .register_handler(
            &g.managers[1],
            Arc::new(move |a: &mut LockArgs| {
                seen.lock().unwrap().push(a.clone());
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

    let granted = c.lock_exclusive(CancellationToken::new(), args()).await.unwrap();

    assert!(granted);
    let seen = got.lock().unwrap();
    assert_eq!(seen.len(), 1);
    let a = &seen[0];
    assert_eq!(
        (a.uid.as_str(), a.owner.as_str(), a.source.as_str(), a.quorum),
        ("uid-1", "node-a", "test", Some(2))
    );
    assert_eq!(a.resources, vec!["bucket/obj".to_string()]);
    g.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn conflict_and_not_found_are_a_plain_false_not_an_error() {
    let (g, c) = pair().await;
    LOCK_RPCR_LOCK
        .register_handler(&g.managers[1], answer(s3lite_dsync::RESP_LOCK_CONFLICT, ""), &[])
        .unwrap();
    LOCK_RPCR_UNLOCK
        .register_handler(&g.managers[1], answer(s3lite_dsync::RESP_LOCK_NOT_FOUND, ""), &[])
        .unwrap();

    assert!(
        !c.r_lock(CancellationToken::new(), args()).await.unwrap(),
        "someone else holds it"
    );
    assert!(
        !c.r_unlock(CancellationToken::new(), args()).await.unwrap(),
        "the lock is already gone"
    );
    g.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_lock_server_that_has_not_started_is_the_typed_not_initialized_error() {
    let (g, c) = pair().await;
    LOCK_RPC_REFRESH
        .register_handler(&g.managers[1], answer(s3lite_dsync::RESP_LOCK_NOT_INITIALIZED, ""), &[])
        .unwrap();

    let error = c.refresh(CancellationToken::new(), args()).await.unwrap_err();

    assert_eq!(
        s3lite_errkit::find::<_, LockError>(&error),
        Some(&LockError::NotInitialized),
        "{error:?}"
    );
    g.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn any_other_code_carries_the_server_text_as_the_error() {
    let (g, c) = pair().await;
    LOCK_RPC_UNLOCK
        .register_handler(&g.managers[1], answer(s3lite_dsync::RESP_ERR, "disk exploded"), &[])
        .unwrap();

    let error = c.unlock_exclusive(CancellationToken::new(), args()).await.unwrap_err();

    assert_eq!(error.to_string(), "disk exploded");
    g.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_peer_without_the_handler_fails_the_call() {
    let (g, c) = pair().await;

    let error = c.force_unlock(CancellationToken::new(), args()).await.unwrap_err();

    assert!(error.to_string().contains("Invalid Handler for type"), "{error}");
    g.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_net_locker_view_delegates_and_reports_the_remote_and_its_state() {
    let (g, c) = pair().await;
    LOCK_RPC_LOCK
        .register_handler(&g.managers[1], answer(s3lite_dsync::RESP_OK, ""), &[])
        .unwrap();
    let locker: Arc<dyn NetLocker> = Arc::new(c);

    assert!(locker.lock_exclusive(CancellationToken::new(), args()).await.unwrap());
    assert!(locker.is_online());
    assert!(!locker.is_local());
    assert_eq!(locker.string(), g.hosts[1]);
    assert!(locker.close().is_ok());

    g.managers[1].debug_msg(grid::DEBUG_SHUTDOWN, &[]);
    eventually("the lock grid link to drop", 20, || !locker.is_online()).await;
    g.cleanup();
}
