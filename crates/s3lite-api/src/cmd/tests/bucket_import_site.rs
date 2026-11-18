//! The import of bucket metadata into a site that is joined with another one: the versioning the pair cannot do without is
//! refused, and what the import changes is told to the peer, which answers for a bucket it lacks.
use super::bucket_metadata_edges::{S3_NS, accepted, archive, refused, versioning_xml};
use super::server::{ROOT_ACCESS_KEY, ROOT_SECRET_KEY, Reply, TestServer};

const QUOTA: &str = r#"{"quota":1048576,"quotatype":"hard"}"#;

fn site(name: &str, server: &TestServer) -> serde_json::Value {
    serde_json::json!({"name": name, "endpoints": format!("http://{}", server.address()), "accessKey": ROOT_ACCESS_KEY, "secretKey": ROOT_SECRET_KEY})
}

async fn joined_pair(tag: &str) -> (TestServer, TestServer) {
    let first = TestServer::start_listening(&format!("{tag}-first")).await;
    let second = TestServer::start_listening(&format!("{tag}-second")).await;
    let joined = first.put("/api/v1/site-replication", serde_json::json!([site("alpha", &first), site("beta", &second)]).to_string()).await;
    assert_eq!(joined.status, 200, "{}", joined.text());
    (first, second)
}

fn policy(bucket: &str) -> String {
    format!(r#"{{"Version":"2012-10-17","Statement":[{{"Effect":"Allow","Principal":{{"AWS":["*"]}},"Action":["s3:GetObject"],"Resource":["arn:aws:s3:::{bucket}/*"]}}]}}"#)
}

fn bucket_error(report: &Reply, bucket: &str) -> String {
    report.json()["buckets"][bucket]["error"].as_str().unwrap_or_default().to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pair_of_sites_keeps_its_versioning_from_being_suspended_or_partly_excluded() {
    let (first, _second) = joined_pair("meta-site-versioning").await;
    let excluded = format!(r#"<VersioningConfiguration xmlns="{S3_NS}"><Status>Enabled</Status><ExcludedPrefixes><Prefix>logs/</Prefix></ExcludedPrefixes></VersioningConfiguration>"#);
    let reply = first.put("/api/v1/bucket-metadata", archive(&[("paused/versioning.xml", versioning_xml("Suspended")), ("partial/versioning.xml", excluded), ("whole/versioning.xml", versioning_xml("Enabled"))])).await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    for bucket in ["paused", "partial"] {
        assert!(refused(&reply, bucket, "versioning").contains("Cluster replication is enabled"), "{}", reply.text());
    }
    accepted(&reply, "whole", "versioning");
}

#[tokio::test(flavor = "multi_thread")]
async fn what_an_import_changes_is_told_to_the_peer_that_has_the_bucket() {
    let (first, second) = joined_pair("meta-site-told").await;
    second.make_bucket("shared").await;
    let cors = format!(r#"<CORSConfiguration xmlns="{S3_NS}"><CORSRule><AllowedOrigin>*</AllowedOrigin><AllowedMethod>GET</AllowedMethod></CORSRule></CORSConfiguration>"#);
    let tagging = format!(r#"<Tagging xmlns="{S3_NS}"><TagSet><Tag><Key>team</Key><Value>storage</Value></Tag></TagSet></Tagging>"#);
    let reply = first.put("/api/v1/bucket-metadata", archive(&[("shared/quota.json", QUOTA.to_string()), ("shared/policy.json", policy("shared")), ("shared/tagging.xml", tagging), ("shared/cors.xml", cors)])).await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    assert_eq!(bucket_error(&reply, "shared"), "", "{}", reply.text());
    let cleared = first.put("/api/v1/bucket-metadata", archive(&[("shared/policy.json", r#"{"Version":"2012-10-17","Statement":[]}"#.to_string())])).await;
    assert_eq!(bucket_error(&cleared, "shared"), "", "{}", cleared.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_without_the_bucket_refuses_what_the_import_tells_it() {
    let (first, _second) = joined_pair("meta-site-refused").await;
    let reply = first.put("/api/v1/bucket-metadata", archive(&[("lonely/quota.json", QUOTA.to_string())])).await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    assert!(!bucket_error(&reply, "lonely").is_empty(), "the peer has no bucket lonely: {}", reply.text());
}
