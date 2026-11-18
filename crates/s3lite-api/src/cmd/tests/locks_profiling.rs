//! The locks a cluster lists and releases, and the profiling calls: who may call, a profile of the node, what a client that
//! went away leaves, and the duration of a profile.
use super::admin_support::admin_call;
use super::server::TestServer;
use crate::cmd::*;
use crate::internal::dsync::LockArgs;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

/// A profiler that has recorded something.
struct Recorded;

impl SrvProfiler for Recorded {
    fn records(&self) -> HashMap<String, Vec<u8>> {
        HashMap::from([("details".to_string(), b"more bytes".to_vec())])
    }

    fn stop(&self) -> anyhow::Result<Vec<u8>> {
        Ok(b"bytes of the profile".to_vec())
    }

    fn extension(&self) -> String {
        "txt".to_string()
    }
}

fn recorded(server: &TestServer) {
    server.app.tele.profiler.lock().insert("cpu".to_string(), Box::new(Recorded));
}

async fn user_without_rights(server: &TestServer) {
    assert_eq!(server.put("/api/v1/users/nobody", r#"{"secretKey":"nobody-secret-12","status":"enabled"}"#).await.status, 200);
}

#[test]
fn a_profile_runs_a_minute_unless_it_names_its_duration() {
    assert_eq!(parse_profile_duration(""), Some(Duration::from_secs(60)));
    assert_eq!(parse_profile_duration("2s"), Some(Duration::from_secs(2)));
    assert_eq!(parse_profile_duration("-5s"), Some(Duration::ZERO), "a negative duration is no time");
    assert_eq!(parse_profile_duration("soon"), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_locks_that_are_held_are_listed_and_released() {
    let server = TestServer::start("locks-held").await;
    server.app.rt.is_dist_erasure.store(true, std::sync::atomic::Ordering::SeqCst);
    let locker = Arc::new(LocalLocker::new(server.app));
    *server.app.infra.lock_server.write() = Some(locker.clone());
    let args = LockArgs { uid: "uid-1".to_string(), resources: vec!["bucket/object".to_string()], owner: "owner".to_string(), ..Default::default() };
    assert!(locker.lock_exclusive(Default::default(), args).await.unwrap());
    let listed = server.get("/api/v1/locks?stale=true").await;
    assert_eq!(listed.status, 200, "{}", listed.text());
    assert_eq!((listed.json()[0]["resource"].as_str(), listed.json()[0]["type"].as_str()), (Some("bucket/object"), Some("WRITE")), "{}", listed.text());
    assert_eq!(server.delete("/api/v1/locks?paths=bucket/object").await.status, 200);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_profiling_calls_need_the_profiling_action_and_the_notification_system() {
    let server = TestServer::start("profiling-refused").await;
    user_without_rights(&server).await;
    for (method, path) in [("POST", "/api/v1/profiling?profilerType=cpu"), ("GET", "/api/v1/profiling"), ("POST", "/api/v1/profile?profilerType=cpu&duration=1s")] {
        let denied = server.send(server.call(method, path).as_user("nobody", "nobody-secret-12")).await;
        assert_eq!(denied.status, 403, "{path}: {}", denied.text());
    }
    let notification = server.app.notify.notification_sys.write().take();
    let mut seen = Vec::new();
    for (method, path) in [("POST", "/api/v1/profiling?profilerType=cpu"), ("GET", "/api/v1/profiling"), ("POST", "/api/v1/profile?profilerType=cpu&duration=1s")] {
        seen.push((path, server.send(server.call(method, path)).await.status));
    }
    *server.app.notify.notification_sys.write() = notification;
    assert!(seen.iter().all(|(_, status)| *status == 503), "{seen:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_profile_of_the_node_is_downloaded_once_as_a_zip() {
    let server = TestServer::start("profiling-zip").await;
    *server.app.rt.local_node_name.write() = "127.0.0.1:9000".to_string();
    recorded(&server);
    let download = server.open(server.call("GET", "/api/v1/profiling")).await;
    assert_eq!((download.status().as_u16(), download.headers().get("content-type").and_then(|value| value.to_str().ok())), (200, Some("application/zip")));
    let zip = axum::body::to_bytes(download.into_body(), 1 << 20).await.unwrap();
    assert_eq!(&zip[..2], b"PK", "a zip archive");
    assert!(zip.windows(7).any(|window| window == b"cpu.txt"), "the profile is an entry of the archive");
    assert!(server.get("/api/v1/profiling").await.status >= 400, "the profile is taken once");
    recorded(&server);
    let profile = server.post("/api/v1/profile?profilerType=cpu&duration=1s", "").await;
    assert_eq!(profile.status, 200, "{}", profile.text());
    assert_eq!(&profile.body[..2], b"PK");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_profile_that_the_client_does_not_wait_for_is_not_kept_running() {
    let server = TestServer::start("profiling-gone").await;
    let call = server.call("POST", "/api/v1/profile?profilerType=cpu&duration=30s");
    assert!(tokio::time::timeout(Duration::from_millis(500), server.send(call)).await.is_err(), "the profile has not ended");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let (call, ctx) = admin_call(&server, "POST", "/api/v1/profile?profilerType=cpu&duration=30s", &[]);
    let handlers = AdminAPIHandlers { app: server.app };
    let canceling = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        ctx.cancel();
    });
    let reply = handlers.profile_handler(call).await;
    canceling.await.unwrap();
    let error = reply.err().expect("a client that is gone");
    assert_eq!(error.0.status(), 499, "the reply of a disconnected client");
}

#[test]
fn a_shared_buffer_collects_what_is_written_and_hands_it_out_once() {
    use std::io::Write;
    let buffer = SharedBuf::default();
    let mut writer = buffer.clone();
    writer.write_all(b"first ").unwrap();
    writer.write_all(b"second").unwrap();
    writer.flush().unwrap();
    assert_eq!(buffer.take(), b"first second");
    assert!(buffer.take().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_lock_calls_need_their_admin_actions() {
    let server = TestServer::start("locks-denied").await;
    server.app.rt.is_dist_erasure.store(true, std::sync::atomic::Ordering::SeqCst);
    user_without_rights(&server).await;
    for (method, path) in [("GET", "/api/v1/locks"), ("DELETE", "/api/v1/locks?paths=a/b")] {
        let denied = server.send(server.call(method, path).as_user("nobody", "nobody-secret-12")).await;
        assert_eq!(denied.status, 403, "{method}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn profiling_needs_a_name_of_this_node_that_is_a_host() {
    let server = TestServer::start("profiling-name").await;
    *server.app.rt.local_node_name.write() = "not a host: at all".to_string();
    let refused = server.post("/api/v1/profiling?profilerType=cpu", "").await;
    assert_eq!(refused.status / 100, 5, "{}", refused.text());
}
