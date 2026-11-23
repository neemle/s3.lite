use crate::cmd::*;
use crate::cmd::tests::faulty_objects::FaultyObjects;
use crate::cmd::tests::server::{ROOT_ACCESS_KEY, ROOT_SECRET_KEY, TestServer};
use crate::cmd::rest_kit::{AdminCall, RestReq};
use axum::body::Body;
use s3lite_ctx::Ctx;
use s3lite_testkit::http_server::{HttpServer, Req, Resp};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use crate::cmd::tests::replication_probe_flows::target_that::{metrics_when, replicating_pair};
use crate::cmd::tests::replication_probe_flows::unencodable::Unencodable;

async fn replicate_object(source: &TestServer, name: &str) {
    let upload = s3lite_s3client::ObjectUpload::new("docs", name, std::io::Cursor::new(b"report".to_vec()), 6);
    source.s3_client().put_object(&Ctx::background(), upload, Default::default()).await.expect("the object is stored through the S3 front");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_metrics_of_a_target_carry_its_bandwidth_when_it_has_a_limit() {
    let (source, target, arn) = replicating_pair("repl-metrics").await;
    let before = source.get("/api/v1/buckets/docs/replication/metrics").await;
    assert_eq!(before.status, 200, "{}", before.text());
    assert!(before.json()["currStats"].get("Stats").is_none(), "nothing replicated yet: {}", before.text());
    replicate_object(&source, "first.txt").await;
    let unlimited = metrics_when(&source, &arn, |stat| !stat.is_null()).await;
    assert_eq!(unlimited["currStats"]["Stats"][&arn]["limitInBits"], 0, "a target without a limit has none in its stats: {unlimited}");
    let limited = format!(r#"{{"arn":"{arn}","sourcebucket":"docs","endpoint":"{}","credentials":{{"accessKey":"{ROOT_ACCESS_KEY}","secretKey":"{ROOT_SECRET_KEY}"}},"targetbucket":"copy","secure":false,"type":"replication","region":"us-east-1","bandwidthlimit":200000000}}"#, target.address());
    let updated = source.put("/api/v1/buckets/docs/replication-targets?update=true&bandwidth=true", limited).await;
    assert_eq!(updated.status, 200, "{}", updated.text());
    replicate_object(&source, "second.txt").await;
    let with_limit = metrics_when(&source, &arn, |stat| stat["limitInBits"] == 200_000_000).await;
    assert_eq!(with_limit["currStats"]["Stats"][&arn]["limitInBits"], 200_000_000, "{with_limit}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_replication_calls_of_a_bucket_are_denied_to_a_user_without_the_actions() {
    use super::super::identity_world::{Who, send_as, start_with_users};
    let server = start_with_users("repl-denied").await;
    server.make_bucket("docs").await;
    for (method, path) in [("PUT", "reset"), ("GET", "reset-status"), ("GET", "metrics"), ("GET", "check")] {
        let reply = send_as(&server, &Who::user("bob"), method, &format!("/api/v1/buckets/docs/replication/{path}"), "").await;
        assert_eq!(reply.status, 403, "{method} {path}: {}", reply.text());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reply_that_cannot_be_encoded_is_an_internal_error() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let request = http::Request::builder().uri("/api/v1/buckets/docs/replication/metrics").body(Body::empty()).unwrap();
    let call = AdminCall::new(app, "Test", RestReq::new(request), (Ctx::background(), HashMap::new()));
    let failed = json_reply(&call, serde_json::to_vec(&Unencodable)).err().expect("the value does not encode");
    assert_eq!(failed.0.status().as_u16(), 500);
}
