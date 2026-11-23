//! The lock server of a node: exclusive and shared locks, refresh, unlock and force unlock answer with the reply codes the
//! dsync client reads, and the maintenance loop discards the locks nobody refreshes.
use anyhow::anyhow;
use crate::cmd::resource;
use crate::cmd::lock_rest_server::{LOCK_MAINTENANCE_INTERVAL, LockRESTServer, lock_maintenance};
use crate::cmd::peer_rest_server::reply;
use s3lite_rpc_proto::cmd::LockError;
use s3lite_services::cmd::{AppState, new_local_locker};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use crate::internal::dsync::{self, LockArgs};
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

fn server() -> LockRESTServer {
    let state: &'static AppState = Box::leak(Box::new(AppState::new()));
    LockRESTServer { ll: Arc::new(new_local_locker(state)) }
}

fn lock_args(uid: &str, resource: &str) -> LockArgs {
    LockArgs { uid: uid.to_string(), resources: vec![resource.to_string()], owner: "owner".to_string(), quorum: Some(2), ..Default::default() }
}

#[tokio::test]
async fn an_exclusive_lock_is_refused_while_another_holds_it() {
    let server = server();
    assert_eq!(server.lock_handler(&mut lock_args("a", "bucket/object")).await.0.code, dsync::RESP_OK);
    assert_eq!(server.lock_handler(&mut lock_args("b", "bucket/object")).await.0.code, dsync::RESP_LOCK_CONFLICT);
    assert_eq!(server.unlock_handler(&mut lock_args("a", "bucket/object")).await.0.code, dsync::RESP_OK);
    assert_eq!(server.lock_handler(&mut lock_args("b", "bucket/object")).await.0.code, dsync::RESP_OK);
}

#[tokio::test]
async fn a_lock_request_without_quorum_is_served() {
    let server = server();
    let mut without = LockArgs { uid: "a".to_string(), resources: vec!["bucket/object".to_string()], ..Default::default() };
    assert_eq!(server.lock_handler(&mut without).await.0.code, dsync::RESP_OK);
    let mut shared = LockArgs { uid: "b".to_string(), resources: vec!["bucket/other".to_string()], ..Default::default() };
    assert_eq!(server.r_lock_handler(&mut shared).await.0.code, dsync::RESP_OK);
}

#[tokio::test]
async fn shared_locks_coexist_and_keep_writers_out() {
    let server = server();
    assert_eq!(server.r_lock_handler(&mut lock_args("a", "bucket/object")).await.0.code, dsync::RESP_OK);
    assert_eq!(server.r_lock_handler(&mut lock_args("b", "bucket/object")).await.0.code, dsync::RESP_OK);
    assert_eq!(server.lock_handler(&mut lock_args("c", "bucket/object")).await.0.code, dsync::RESP_LOCK_CONFLICT);
    assert_eq!(server.r_unlock_handler(&mut lock_args("a", "bucket/object")).await.0.code, dsync::RESP_OK);
    assert_eq!(server.r_unlock_handler(&mut lock_args("b", "bucket/object")).await.0.code, dsync::RESP_OK);
    assert_eq!(server.lock_handler(&mut lock_args("c", "bucket/object")).await.0.code, dsync::RESP_OK);
}

#[tokio::test]
async fn unlocking_the_wrong_kind_of_lock_is_an_error_with_its_text() {
    let server = server();
    server.r_lock_handler(&mut lock_args("a", "read")).await;
    let (reply, error) = server.unlock_handler(&mut lock_args("a", "read")).await;
    assert!(error.is_none());
    assert_eq!(reply.code, dsync::RESP_ERR);
    assert!(reply.err.contains("unlock attempted on a read locked entity: read"), "{}", reply.err);

    server.lock_handler(&mut lock_args("b", "write")).await;
    let (reply, _) = server.r_unlock_handler(&mut lock_args("b", "write")).await;
    assert_eq!(reply.code, dsync::RESP_ERR);
    assert!(reply.err.contains("RUnlock attempted on a write locked entity: write"), "{}", reply.err);
}

#[tokio::test]
async fn a_shared_lock_names_exactly_one_resource() {
    let server = server();
    let mut two = LockArgs { uid: "a".to_string(), resources: vec!["one".to_string(), "two".to_string()], ..Default::default() };
    let (reply, _) = server.r_lock_handler(&mut two).await;
    assert_eq!(reply.code, dsync::RESP_ERR);
    assert!(reply.err.contains("more than one resource"), "{}", reply.err);
}

#[tokio::test]
async fn a_shared_unlock_without_a_resource_is_an_error_not_a_panic() {
    let server = server();
    let mut none = LockArgs { uid: "a".to_string(), ..Default::default() };
    let (reply, _) = server.r_unlock_handler(&mut none).await;
    assert_eq!(reply.code, dsync::RESP_ERR);
    assert!(reply.err.contains("called with 0 resources, want one"), "{}", reply.err);
}

#[tokio::test]
async fn unlocking_what_nobody_holds_is_not_an_error() {
    let server = server();
    assert_eq!(server.unlock_handler(&mut lock_args("a", "nothing")).await.0.code, dsync::RESP_OK);
    assert_eq!(server.r_unlock_handler(&mut lock_args("a", "nothing")).await.0.code, dsync::RESP_OK);
}

#[tokio::test]
async fn a_refresh_finds_the_lock_of_its_uid_only() {
    let server = server();
    server.lock_handler(&mut lock_args("held", "bucket/object")).await;
    assert_eq!(server.refresh_handler(&mut lock_args("held", "bucket/object")).await.0.code, dsync::RESP_OK);
    assert_eq!(server.refresh_handler(&mut lock_args("other", "bucket/object")).await.0.code, dsync::RESP_LOCK_NOT_FOUND);
}

#[tokio::test]
async fn force_unlock_releases_by_uid_or_by_resource() {
    let server = server();
    server.lock_handler(&mut lock_args("a", "one")).await;
    server.lock_handler(&mut lock_args("b", "two")).await;
    let mut by_uid = lock_args("a", "");
    by_uid.resources.clear();
    assert_eq!(server.force_unlock_handler(&mut by_uid).await.0.code, dsync::RESP_OK);
    assert_eq!(server.lock_handler(&mut lock_args("c", "one")).await.0.code, dsync::RESP_OK);

    let mut by_resource = lock_args("", "two");
    by_resource.uid.clear();
    assert_eq!(server.force_unlock_handler(&mut by_resource).await.0.code, dsync::RESP_OK);
    assert_eq!(server.lock_handler(&mut lock_args("d", "two")).await.0.code, dsync::RESP_OK);
}

#[test]
fn the_reply_code_names_the_error_the_lock_table_knows() {
    for (error, code) in [
        (LockError::NotInitialized, dsync::RESP_LOCK_NOT_INITIALIZED),
        (LockError::Conflict, dsync::RESP_LOCK_CONFLICT),
        (LockError::NotFound, dsync::RESP_LOCK_NOT_FOUND),
    ] {
        let (reply, remote) = LockRESTServer::make_resp(Some(error.into()));
        assert_eq!((reply.code, reply.err.as_str(), remote.is_none()), (code, "", true));
    }
    let (reply, _) = LockRESTServer::make_resp(Some(anyhow::anyhow!("disk on fire")));
    assert_eq!((reply.code, reply.err.as_str()), (dsync::RESP_ERR, "disk on fire"));
    assert_eq!(LockRESTServer::make_resp(None).0.code, dsync::RESP_OK);
}

#[tokio::test(start_paused = true)]
async fn the_maintenance_loop_cleans_up_every_interval_until_it_is_cancelled() {
    let locker = server().ll;
    assert!(locker.stats().last_cleanup.is_none());
    let stop = CancellationToken::new();
    let task = tokio::spawn(lock_maintenance(locker.clone(), stop.clone()));
    tokio::time::sleep(LOCK_MAINTENANCE_INTERVAL + Duration::from_secs(1)).await;
    assert!(locker.stats().last_cleanup.is_some(), "a cleanup ran after one interval");
    stop.cancel();
    task.await.unwrap();
}
