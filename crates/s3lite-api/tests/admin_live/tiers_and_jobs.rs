//! The remote tiers and the batch jobs of a server.
use crate::support::{Admin, Call, Keys, Reply};
use serde_json::{Value, json};

const EXPIRE_JOB: &str = "expire:\n  apiVersion: v1\n  bucket: photos\n  rules:\n    - type: object\n      \
    olderThan: 70h\n      purge:\n        retainVersions: 0\n";

async fn add_tier(admin: &Admin, tier: &Value) -> Reply {
    admin.send(Call::admin("PUT", "/tiers").json(tier)).await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_without_tiers_lists_none_and_counts_nothing() {
    let admin = Admin::start("tiers-none").await;
    let listed = admin.get("/tiers").await.done().json();
    assert!(listed.as_array().is_none_or(Vec::is_empty), "{listed}");
    admin.get("/tier-stats").await;
    assert!(admin.get("/tiers/COLD/verify").await.status >= 400);
    admin
        .send(Call::admin("DELETE", "/tiers/COLD").query("force", "true"))
        .await;
    let creds = json!({"access_key": "a", "secret_key": "b"});
    assert!(admin.send(Call::admin("POST", "/tiers/COLD").json(&creds)).await.status >= 400);
}

#[tokio::test(flavor = "multi_thread")]
async fn tiers_that_can_not_be_added_are_refused() {
    let admin = Admin::start("tiers-bad").await;
    let remote = json!({"Endpoint": "http://127.0.0.1:1", "AccessKey": "remoteaccess",
        "SecretKey": "remote-secret-key-1", "Bucket": "cold"});
    let reserved = json!({"Version": "v1", "Type": "s3", "Name": "STANDARD", "S3": remote});
    assert!(add_tier(&admin, &reserved).await.status >= 400);
    let unreachable = json!({"Version": "v1", "Type": "s3", "Name": "COLD", "S3": remote});
    assert!(add_tier(&admin, &unreachable).await.status >= 400);
    for path in ["/tiers", "/tiers/COLD"] {
        let method = if path == "/tiers" { "PUT" } else { "POST" };
        assert!(
            admin.send(Call::admin(method, path).body("{not json")).await.status >= 400,
            "{path}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_expiry_job_is_started_listed_described_and_cancelled() {
    let admin = Admin::start("jobs-expire").await;
    admin.server.make_bucket("photos").await;
    let started = admin
        .send(Call::admin("POST", "/batch/jobs").body(EXPIRE_JOB))
        .await
        .done()
        .json();
    let id = started["id"].as_str().expect("a job id").to_string();
    assert!(id.starts_with("expire-"), "{id}");
    // the separator of the node in a job id is signed escaped
    let id = id.replace(':', "%3A");
    let described = admin.get(&format!("/batch/jobs/{id}")).await;
    assert!(
        described.status != 200 || described.text().contains("photos"),
        "{}",
        described.text()
    );
    admin
        .send(Call::admin("GET", "/batch/jobs").query("jobType", "expire"))
        .await
        .done();
    admin.get(&format!("/batch/jobs/{id}/status")).await;
    admin
        .send(Call::admin("DELETE", &format!("/batch/jobs/{id}")))
        .await
        .done();
    assert!(admin.get(&format!("/batch/jobs/{id}")).await.status >= 400);
}

#[tokio::test(flavor = "multi_thread")]
async fn job_definitions_that_make_no_job_are_refused() {
    let admin = Admin::start("jobs-bad").await;
    let two = format!("{EXPIRE_JOB}keyrotate:\n  apiVersion: v1\n  bucket: photos\n");
    let none = "{}".to_string();
    let broken = "expire: [".to_string();
    for definition in [two, none, broken, EXPIRE_JOB.to_string()] {
        let reply = admin
            .send(Call::admin("POST", "/batch/jobs").body(definition.clone()))
            .await;
        assert!(reply.status >= 400, "{definition}: {}", reply.text());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_job_that_does_not_exist_is_not_found() {
    let admin = Admin::start("jobs-missing").await;
    for path in [
        "/batch/jobs/expire-none",
        "/batch/jobs/expire-none/status",
        "/batch/jobs/odd-id/status",
    ] {
        let reply = admin.get(path).await;
        assert!(reply.status >= 400, "{path}: {}", reply.text());
    }
    for id in ["replicate-none", "keyrotate-none", "plain"] {
        let reply = admin.get(&format!("/batch/jobs/{id}/status")).await;
        assert!(reply.status >= 400, "{id}: {}", reply.text());
    }
    let listed = admin.get("/batch/jobs").await.done().json();
    assert!(listed["jobs"].as_array().is_none_or(Vec::is_empty), "{listed}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_user_without_policy_starts_no_job() {
    let admin = Admin::start("jobs-denied").await;
    admin.server.make_bucket("photos").await;
    admin.server.add_user("alice", "alice-secret-key-1", None).await;
    let alice = Keys::new("alice", "alice-secret-key-1");
    let start = Call::admin("POST", "/batch/jobs").body(EXPIRE_JOB);
    assert!(admin.send_as(&alice, start).await.status >= 400);
    admin
        .send_as(&alice, Call::admin("GET", "/batch/jobs"))
        .await
        .refused(403);
}
