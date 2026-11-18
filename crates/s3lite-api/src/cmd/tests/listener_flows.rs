//! A server that listens on a loopback port and serves the S3 front next to its surfaces, as a booted server does: the calls
//! that the server makes to its own S3 endpoint (the object speed test) and to a remote one run end to end.
use super::server::TestServer;
use s3lite_ctx::Ctx;

fn json_lines(text: &str) -> Vec<serde_json::Value> {
    text.lines().filter(|line| !line.trim().is_empty()).map(|line| serde_json::from_str(line).unwrap_or_else(|error| panic!("{line}: {error}"))).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_listener_serves_the_s3_front_over_the_object_layer() {
    let server = TestServer::start_listening("listen-s3").await;
    server.make_bucket("data").await;
    server.put_object("data", "a.txt", b"hello").await;
    let client = server.s3_client();
    assert!(client.bucket_exists(&Ctx::background(), "data").await.unwrap());
    assert!(!client.bucket_exists(&Ctx::background(), "nodata").await.unwrap());
    let info = client.stat_object(&Ctx::background(), "data", "a.txt", Default::default()).await.unwrap();
    assert_eq!(info.size, 5);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_object_speed_test_writes_and_reads_through_the_own_endpoint() {
    let server = TestServer::start_listening("listen-speed").await;
    let reply = server.post("/api/v1/speedtest/object?size=65536&concurrent=2&duration=1s&autotune=false", "").await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    let results = json_lines(&reply.text());
    let last = results.last().unwrap_or_else(|| panic!("no result in {}", reply.text()));
    assert_eq!(last["size"], 65536, "{last}");
    assert!(last["PUTStats"]["throughputPerSec"].as_u64().unwrap_or(0) > 0, "{last}");
    assert!(last["GETStats"]["throughputPerSec"].as_u64().unwrap_or(0) > 0, "{last}");
}
