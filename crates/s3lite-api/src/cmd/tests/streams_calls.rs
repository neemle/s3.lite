//! The streams of the admin API that run until the client leaves: the trace of the calls and the console log.
use super::server::TestServer;
use crate::admin_types;
use crate::cmd::*;
use futures::StreamExt;
use std::time::Duration;

type Frames = std::pin::Pin<Box<dyn futures::Stream<Item = std::result::Result<bytes::Bytes, axum::Error>> + Send>>;

async fn frames(server: &TestServer, path: &str) -> Frames {
    let response = server.open(server.call("GET", path)).await;
    assert_eq!(response.status(), 200, "{path}");
    Box::pin(response.into_body().into_data_stream())
}

/// Reads frames until one holds the text, within five seconds.
async fn until_frame_holds(frames: &mut Frames, text: &str, mut tick: impl FnMut()) -> String {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut seen = String::new();
    while tokio::time::Instant::now() < deadline {
        tick();
        if let Ok(Some(Ok(frame))) = tokio::time::timeout(Duration::from_millis(200), frames.next()).await {
            seen.push_str(&String::from_utf8_lossy(&frame));
            if seen.contains(text) {
                return seen;
            }
        }
    }
    panic!("{text:?} did not come in five seconds, got {seen:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_trace_streams_the_calls_it_asked_for_and_refuses_bad_options() {
    let server = TestServer::start("streams-trace").await;
    assert_eq!(server.get("/api/v1/trace?threshold=junk").await.status, 400);
    let mut stream = frames(&server, "/api/v1/trace?s3=true&bootstrap=true").await;
    let publisher = server.app;
    let seen = until_frame_holds(&mut stream, "s3.TraceOne", || {
        publisher.tele.trace.publish(admin_types::TraceInfo { trace_type: admin_types::TRACE_S3, func_name: "s3.TraceOne".to_string(), ..Default::default() });
    })
    .await;
    assert!(seen.contains("s3.TraceOne"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_console_log_replays_the_last_entries_of_the_kinds_asked_for() {
    let server = TestServer::start("streams-log").await;
    let console = server.app.tele.console_sys.read().clone().expect("the console logger");
    let entry = |level: &str, message: &str| admin_types::logger::log::Entry { level: level.to_string(), message: message.to_string(), time: s3lite_time::Timestamp::now(), ..Default::default() };
    for (level, message) in [("ERROR", "disk failed"), ("INFO", "all well")] {
        // the entry is in the ring buffer of the console whatever the writer of the console says of it
        let _ = console.deliver_entry(&s3lite_ctx::Ctx::background(), &entry(level, message)).await;
    }
    let _ = console.deliver_entry(&s3lite_ctx::Ctx::background(), &"a plain message".to_string()).await;
    let mut stream = frames(&server, "/api/v1/log?logType=error&limit=5").await;
    let seen = until_frame_holds(&mut stream, "disk failed", || {}).await;
    assert!(!seen.contains("all well"), "{seen}");
    let mut everything = frames(&server, "/api/v1/log").await;
    until_frame_holds(&mut everything, "all well", || {}).await;
}
