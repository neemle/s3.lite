//! The locks a cluster lists and releases: who may call and what a held lock shows.
use super::server::TestServer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_services::cmd::{
    AuthPorts, BucketConfigUpdates, IamStoreSlots, PoolDecommissionControl,
    RemoteTargetAdministration, RemoteTargetLocks, ReplicationStatsUpdates, new_local_locker,
};
use base64::Engine as _;
use crate::internal::dsync::LockArgs;
use std::sync::Arc;

async fn user_without_rights(server: &TestServer) {
    assert_eq!(server.put("/api/v1/users/nobody", r#"{"secretKey":"nobody-secret-12","status":"enabled"}"#).await.status, 200);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_locks_that_are_held_are_listed_and_released() {
    let server = TestServer::start("locks-held").await;
    server.app.cells.rt.is_dist_erasure.store(true, std::sync::atomic::Ordering::SeqCst);
    let locker = Arc::new(new_local_locker(server.app));
    *server.app.infra.lock_server.write() = Some(locker.clone());
    let args = LockArgs { uid: "uid-1".to_string(), resources: vec!["bucket/object".to_string()], owner: "owner".to_string(), ..Default::default() };
    assert!(locker.lock_exclusive(Default::default(), args).await.unwrap());
    let listed = server.get("/api/v1/locks?stale=true").await;
    assert_eq!(listed.status, 200, "{}", listed.text());
    assert_eq!((listed.json()[0]["resource"].as_str(), listed.json()[0]["type"].as_str()), (Some("bucket/object"), Some("WRITE")), "{}", listed.text());
    assert_eq!(server.delete("/api/v1/locks?paths=bucket/object").await.status, 200);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_lock_calls_need_their_admin_actions() {
    let server = TestServer::start("locks-denied").await;
    server.app.cells.rt.is_dist_erasure.store(true, std::sync::atomic::Ordering::SeqCst);
    user_without_rights(&server).await;
    for (method, path) in [("GET", "/api/v1/locks"), ("DELETE", "/api/v1/locks?paths=a/b")] {
        let denied = server.send(server.call(method, path).as_user("nobody", "nobody-secret-12")).await;
        assert_eq!(denied.status, 403, "{method}");
    }
}
