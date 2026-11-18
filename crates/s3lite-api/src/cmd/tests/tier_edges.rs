//! A tier that works: one server stores its cold data on another (the S3 front of the second server), and the tier is added,
//! listed, verified, edited and removed; and what happens to the calls when the configuration cannot be read or saved.
use super::faulty_objects::FaultyObjects;
use super::server::{ROOT_ACCESS_KEY, ROOT_SECRET_KEY, TestServer};

fn tier_config(name: &str, address: &str) -> String {
    format!(r#"{{"Version":"v1","Type":"s3","Name":"{name}","S3":{{"Name":"{name}","Endpoint":"http://{address}","AccessKey":"{ROOT_ACCESS_KEY}","SecretKey":"{ROOT_SECRET_KEY}","Bucket":"cold","Prefix":"p","Region":"us-east-1"}}}}"#)
}

async fn cold_storage(tag: &str) -> TestServer {
    let target = TestServer::start_listening(tag).await;
    target.make_bucket("cold").await;
    target
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tier_is_added_listed_verified_edited_and_removed() {
    let target = cold_storage("tiers-target").await;
    let server = TestServer::start("tiers-source").await;
    let added = server.put("/api/v1/tiers", tier_config("COLD", target.address())).await;
    assert_eq!(added.status, 200, "{}", added.text());
    let listed = server.get("/api/v1/tiers").await.json();
    assert_eq!((listed.as_array().map(Vec::len), listed[0]["Name"].as_str()), (Some(1), Some("COLD")), "{listed}");
    assert_eq!(server.put("/api/v1/tiers", tier_config("COLD", target.address())).await.status, 409, "a name in use");
    let verified = server.get("/api/v1/tiers/COLD/verify").await;
    assert_eq!(verified.status, 200, "{}", verified.text());
    let edited = server.post("/api/v1/tiers/COLD", format!(r#"{{"access":"{ROOT_ACCESS_KEY}","secret":"{ROOT_SECRET_KEY}"}}"#)).await;
    assert_eq!(edited.status, 200, "{}", edited.text());
    let removed = server.delete("/api/v1/tiers/COLD?force=true").await;
    assert_eq!(removed.status, 200, "{}", removed.text());
    assert_eq!(server.get("/api/v1/tiers").await.json(), serde_json::json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_body_that_is_too_large_is_refused_by_the_tier_calls() {
    let server = TestServer::start("tiers-large").await;
    let large = vec![b' '; (2 << 20) as usize];
    assert_eq!(server.put("/api/v1/tiers", large.clone()).await.status, 400);
    assert_eq!(server.post("/api/v1/tiers/COLD", large).await.status, 400);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tier_is_not_changed_when_the_configuration_cannot_be_read_or_saved() {
    let target = cold_storage("tiers-target-faulty").await;
    let server = TestServer::start("tiers-source-faulty").await;
    assert_eq!(server.put("/api/v1/tiers", tier_config("COLD", target.address())).await.status, 200);
    let objects = FaultyObjects::install(server.app);
    let creds = format!(r#"{{"access":"{ROOT_ACCESS_KEY}","secret":"{ROOT_SECRET_KEY}"}}"#);
    objects.fail("put_object");
    let mut saving = Vec::new();
    saving.push(("add", server.put("/api/v1/tiers", tier_config("WARM", target.address())).await.status));
    saving.push(("edit", server.post("/api/v1/tiers/COLD", creds.clone()).await.status));
    saving.push(("remove", server.delete("/api/v1/tiers/COLD?force=true").await.status));
    assert_eq!(saving, [("add", 500), ("edit", 500), ("remove", 500)]);
    objects.heal("put_object");
    objects.fail("get_object_n_info");
    objects.fail("get_object_info");
    let mut reading = Vec::new();
    reading.push(("add", server.put("/api/v1/tiers", tier_config("HOT", target.address())).await.status));
    reading.push(("edit", server.post("/api/v1/tiers/COLD", creds).await.status));
    reading.push(("remove", server.delete("/api/v1/tiers/COLD?force=true").await.status));
    assert_eq!(reading, [("add", 500), ("edit", 500), ("remove", 500)]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tier_with_data_in_its_bucket_is_not_removed_without_force_and_the_stats_need_the_storage() {
    let target = cold_storage("tiers-target-full").await;
    let server = TestServer::start("tiers-source-full").await;
    assert_eq!(server.put("/api/v1/tiers", tier_config("COLD", target.address())).await.status, 200);
    target.put_object("cold", "p/object", b"cold data").await;
    let kept = server.delete("/api/v1/tiers/COLD").await;
    assert_eq!(kept.status / 100, 4, "{}", kept.text());
    let objects = FaultyObjects::install(server.app);
    objects.fail("get_object_n_info");
    objects.fail("get_object_info");
    let stats = server.get("/api/v1/tier-stats").await;
    assert_eq!(stats.status / 100, 5, "{}", stats.text());
}
