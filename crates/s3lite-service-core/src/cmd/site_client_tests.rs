use super::*;

#[tokio::test]
async fn a_site_client_preserves_the_endpoint_and_reports_closure_of_its_stream() {
    let (stream, peer) = tokio::io::duplex(1024);
    let rpc = sitepb::over(stream, "replication-unit-user", "unit-site-signing-key").unwrap();
    let client = SiteClient::from_rpc(rpc, "https://peer.example".to_owned());
    assert_eq!(client.endpoint(), "https://peer.example");

    drop(peer);
    let call = tokio::time::timeout(Duration::from_secs(3), client.iam_revisions(None)).await;
    assert!(call.unwrap().is_err(), "a closed stream must report a transport failure");
}
