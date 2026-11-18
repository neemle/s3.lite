//! `/api/v1/info`, `/storage` and `/usage` against a running server.
use super::server::TestServer;

#[tokio::test(flavor = "multi_thread")]
async fn storage_info_lists_the_four_drives() {
    let server = TestServer::start("info").await;
    let reply = server.get("/api/v1/storage").await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    let disks = reply.json()["Disks"].as_array().cloned().unwrap_or_default();
    assert_eq!(disks.len(), 4);
}
