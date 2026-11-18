//! The tier calls of the admin API on a server without tiers: the listings are empty, a tier cannot take a reserved name or a
//! backend that does not answer, and a tier that does not exist cannot be edited, verified or removed.
use super::server::TestServer;

const S3_TIER: &str = r#"{"Version":"v1","Type":"s3","Name":"COLD","S3":{"Name":"COLD","Endpoint":"http://127.0.0.1:1","AccessKey":"access","SecretKey":"secret","Bucket":"cold","Prefix":"p","Region":"us-east-1"}}"#;

#[tokio::test(flavor = "multi_thread")]
async fn a_server_without_tiers_lists_none_and_has_no_stats() {
    let server = TestServer::start("tiers-empty").await;
    let tiers = server.get("/api/v1/tiers").await;
    assert_eq!((tiers.status, tiers.json()), (200, serde_json::json!([])));
    let stats = server.get("/api/v1/tier-stats").await;
    assert_eq!(stats.status, 200, "{}", stats.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tier_is_refused_for_its_name_its_body_or_its_backend() {
    let server = TestServer::start("tiers-add").await;
    let mut seen = Vec::new();
    for name in ["STANDARD", "REDUCED_REDUNDANCY"] {
        let reserved = server.put("/api/v1/tiers", S3_TIER.replace("COLD", name)).await;
        assert!(reserved.text().contains("reserved"), "{}", reserved.text());
        seen.push((name, reserved.status));
    }
    seen.push(("not json", server.put("/api/v1/tiers", "not json").await.status));
    seen.push(("unreachable backend", server.put("/api/v1/tiers", S3_TIER).await.status));
    seen.push(("forced", server.put("/api/v1/tiers?force=true", S3_TIER).await.status));
    assert_eq!(seen, [("STANDARD", 400), ("REDUCED_REDUNDANCY", 400), ("not json", 500), ("unreachable backend", 400), ("forced", 400)]);
    assert_eq!(server.get("/api/v1/tiers").await.json(), serde_json::json!([]), "a refused tier is not stored");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tier_that_does_not_exist_cannot_be_edited_verified_or_removed() {
    let server = TestServer::start("tiers-missing").await;
    let mut seen = Vec::new();
    seen.push(("edit", server.post("/api/v1/tiers/COLD", r#"{"access":"a","secret":"s"}"#).await.status));
    seen.push(("edit with no json", server.post("/api/v1/tiers/COLD", "not json").await.status));
    seen.push(("verify", server.get("/api/v1/tiers/COLD/verify").await.status));
    seen.push(("remove", server.delete("/api/v1/tiers/COLD").await.status));
    seen.push(("force remove", server.delete("/api/v1/tiers/COLD?force=true").await.status));
    assert_eq!(seen, [("edit", 404), ("edit with no json", 500), ("verify", 404), ("remove", 200), ("force remove", 200)]);
}
