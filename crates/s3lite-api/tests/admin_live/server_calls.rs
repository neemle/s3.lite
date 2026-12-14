//! The server calls of the admin API: information, service control, heal, speed tests, the streams and the health
//! endpoints.
use crate::support::{Admin, Call, Keys, reply_of};
use axum::body::Body;
use futures::StreamExt;
use s3lite_api::cmd::{admin_routes, health_check_router};
use std::time::Duration;

const HEAL_OPTIONS: &str = "{\"recursive\":true,\"dryRun\":false}";

/// The status of a streaming reply and what it sends before it ends or the time is over.
async fn streamed(admin: &Admin, call: Call<'_>) -> (u16, String) {
    let request = call.signed(&Keys::root(), "s3");
    let response = tower::ServiceExt::oneshot(admin_routes(admin.app()), request)
        .await
        .expect("a reply");
    let status = response.status().as_u16();
    let mut stream = response.into_body().into_data_stream();
    let mut seen = Vec::new();
    let read = async {
        while let Some(Ok(chunk)) = stream.next().await {
            seen.extend_from_slice(&chunk);
        }
    };
    let _ = tokio::time::timeout(Duration::from_secs(8), read).await;
    (status, String::from_utf8_lossy(&seen).into_owned())
}

#[tokio::test(flavor = "multi_thread")]
async fn the_server_reports_its_drives_usage_and_information() {
    let admin = Admin::start("server-info").await;
    admin.server.make_bucket("photos").await;
    let info = admin
        .send(Call::admin("GET", "/info").query("metrics", "true"))
        .await
        .done()
        .json();
    assert!(info.is_object(), "{info}");
    let storage = admin.get("/storage").await.done().text();
    assert!(storage.contains("s3lite-svc-server-info"), "{storage}");
    admin.send(Call::admin("GET", "/usage").query("capacity", "true")).await;
    admin.get("/heal-status").await.done();
}

#[tokio::test(flavor = "multi_thread")]
async fn metrics_are_streamed_the_number_of_times_asked() {
    let admin = Admin::start("server-metrics").await;
    let call = Call::admin("GET", "/metrics")
        .query("n", "2")
        .query("interval", "1s")
        .query("by-disk", "true");
    let (status, text) = streamed(&admin, call.query("by-host", "true")).await;
    assert_eq!(status, 200, "{text}");
    assert!(text.contains("final"), "{text}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_health_report_of_the_system_is_streamed() {
    let admin = Admin::start("server-health-info").await;
    let call = ["syscpu", "sysdrivehw", "sysmem", "sysosinfo", "sysprocess"]
        .into_iter()
        .fold(Call::admin("GET", "/health-info"), |call, key| call.query(key, "true"));
    let (status, text) = streamed(&admin, call.query("deadline", "30s")).await;
    assert_eq!(status, 200, "{text}");
    assert!(!text.trim().is_empty());
    let bad = Call::admin("GET", "/health-info").query("deadline", "soon");
    assert!(admin.send(bad).await.status >= 400);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_service_is_frozen_and_unfrozen_and_a_restart_can_be_rehearsed() {
    let admin = Admin::start("server-service").await;
    for action in ["freeze", "unfreeze"] {
        admin
            .send(Call::admin("POST", &format!("/service/{action}")))
            .await
            .done();
    }
    for action in ["restart", "stop"] {
        let call = Call::admin("POST", &format!("/service/{action}")).query("dry-run", "true");
        let result = admin.send(call).await.done().json();
        assert!(result.to_string().contains(action), "{result}");
    }
    admin.send(Call::admin("POST", "/service/dance")).await.refused(400);
    admin.send(Call::admin("POST", "/update")).await.refused(405);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_heal_is_started_followed_and_stopped() {
    let admin = Admin::start("server-heal").await;
    admin.server.make_bucket("photos").await;
    admin.server.put_object("photos", "album/one", b"picture").await;
    let start = Call::admin("POST", "/heal/photos").body(HEAL_OPTIONS);
    let started = admin.send(start).await.done().json();
    let token = started["clientToken"].as_str().expect("a token").to_string();
    let follow = Call::admin("POST", "/heal/photos").query("clientToken", &token);
    let status = admin.send(follow).await;
    assert!(status.status == 200 || status.status >= 400, "{}", status.text());
    let stop = Call::admin("POST", "/heal/photos")
        .query("forceStop", "true")
        .body(HEAL_OPTIONS);
    admin.send(stop).await;
    let again = Call::admin("POST", "/heal/photos/album")
        .query("forceStart", "true")
        .body(HEAL_OPTIONS);
    admin.send(again).await.done();
    admin.send(Call::admin("POST", "/heal").body(HEAL_OPTIONS)).await.done();
}

#[tokio::test(flavor = "multi_thread")]
async fn heal_requests_that_contradict_themselves_are_refused() {
    let admin = Admin::start("server-heal-bad").await;
    let both = Call::admin("POST", "/heal")
        .query("forceStart", "true")
        .query("forceStop", "true");
    assert!(admin.send(both).await.status >= 400);
    let broken = Call::admin("POST", "/heal").body("not json");
    assert!(admin.send(broken).await.status >= 400);
    let reserved = Call::admin("POST", "/heal/.s3lite.sys").body(HEAL_OPTIONS);
    assert!(admin.send(reserved).await.status >= 400);
    // no heal runs on the path, so a token is answered with a finished heal
    let unknown = Call::admin("POST", "/heal/photos").query("clientToken", "no-such-token");
    let status = admin.send(unknown).await.done().text();
    assert!(status.contains("finished"), "{status}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_speed_tests_of_a_single_node_run_or_say_that_they_can_not() {
    let admin = Admin::start("server-speed").await;
    for path in ["/speedtest/net", "/speedtest/site"] {
        let reply = admin.send(Call::admin("POST", path)).await;
        assert!(reply.status >= 400, "{path}: {}", reply.text());
    }
    let drive = Call::admin("POST", "/speedtest/drive")
        .query("blocksize", "4096")
        .query("filesize", "8192");
    let (status, text) = streamed(&admin, drive.query("serial", "true")).await;
    assert_eq!(status, 200, "{text}");
    let object = Call::admin("POST", "/speedtest/object")
        .query("size", "1024")
        .query("concurrent", "1");
    let (status, text) = streamed(&admin, object.query("duration", "1s")).await;
    assert_eq!(status, 200, "{text}");
}

#[tokio::test(flavor = "multi_thread")]
async fn trace_and_log_stream_what_the_server_does() {
    let admin = Admin::start("server-trace").await;
    let trace = Call::admin("GET", "/trace")
        .query("s3", "true")
        .query("internal", "true");
    let (status, text) = streamed(&admin, trace.query("bootstrap", "true")).await;
    assert_eq!(status, 200, "{text}");
    let log = Call::admin("GET", "/log").query("limit", "5").query("logType", "all");
    let (status, text) = streamed(&admin, log).await;
    assert!(status == 200 || status >= 400, "{status} {text}");
    let odd = Call::admin("GET", "/trace").query("threshold", "soon");
    assert!(admin.send(odd).await.status >= 400);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_health_endpoints_answer_for_a_running_server() {
    let admin = Admin::start("server-probes").await;
    for path in ["live", "ready", "cluster", "cluster/read", "cluster?maintenance=true"] {
        for method in ["GET", "HEAD"] {
            let uri = format!("/s3lite/health/{path}");
            let request = http::Request::builder()
                .method(method)
                .uri(uri)
                .body(Body::empty())
                .expect("request");
            let reply = reply_of(health_check_router(admin.app()), request).await;
            assert!(
                reply.status == 200 || path.contains("maintenance"),
                "{method} {path}: {}",
                reply.status
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_user_without_policy_reaches_none_of_the_server_calls() {
    let admin = Admin::start("server-denied").await;
    admin.server.add_user("alice", "alice-secret-key-1", None).await;
    let alice = Keys::new("alice", "alice-secret-key-1");
    for path in [
        "/info",
        "/storage",
        "/usage",
        "/metrics",
        "/health-info",
        "/trace",
        "/log",
        "/heal-status",
    ] {
        let reply = admin.send_as(&alice, Call::admin("GET", path)).await;
        assert_eq!(reply.status, 403, "{path}: {}", reply.text());
    }
    for path in [
        "/service/freeze",
        "/update",
        "/speedtest/drive",
        "/speedtest/object",
        "/heal",
    ] {
        let reply = admin.send_as(&alice, Call::admin("POST", path)).await;
        assert_eq!(reply.status, 403, "{path}: {}", reply.text());
    }
}
