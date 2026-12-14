//! The quota, the remote targets, the replication calls and the metadata export of buckets.
use crate::support::{Admin, Call, Keys};
use serde_json::json;

async fn with_bucket(tag: &str) -> Admin {
    let admin = Admin::start(tag).await;
    admin.server.make_bucket("photos").await;
    admin
}

#[tokio::test(flavor = "multi_thread")]
async fn a_quota_is_set_and_read() {
    let admin = with_bucket("bucket-quota").await;
    let quota = json!({"quota": 1048576, "size": 1048576, "quotatype": "hard"});
    admin
        .send(Call::admin("PUT", "/buckets/photos/quota").json(&quota))
        .await
        .done();
    let read = admin.get("/buckets/photos/quota").await.done().json();
    assert_eq!(read["size"], 1048576, "{read}");
    for body in [
        json!({"quota": 1, "quotatype": "fifo"}),
        json!({"quota": 1, "quotatype": "soft"}),
        json!("all"),
    ] {
        let reply = admin
            .send(Call::admin("PUT", "/buckets/photos/quota").json(&body))
            .await;
        assert!(reply.status >= 400, "{body}: {}", reply.text());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_settings_of_a_missing_bucket_are_not_found() {
    let admin = Admin::start("bucket-missing").await;
    for path in ["/buckets/absent/quota", "/buckets/absent/replication-targets"] {
        admin.get(path).await.refused(404);
    }
    for path in ["reset-status", "metrics", "check"] {
        let reply = admin.get(&format!("/buckets/absent/replication/{path}")).await;
        assert!(reply.status >= 400, "{path}: {}", reply.text());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_without_replication_has_no_targets_and_no_status() {
    let admin = with_bucket("bucket-no-replication").await;
    let targets = admin.get("/buckets/photos/replication-targets").await;
    assert!(targets.status >= 400 || targets.text() == "null", "{}", targets.text());
    for path in ["reset-status", "metrics", "check"] {
        let reply = admin.get(&format!("/buckets/photos/replication/{path}")).await;
        assert!(reply.status >= 400, "{path}: {}", reply.text());
    }
    let reset = admin
        .send(Call::admin("PUT", "/buckets/photos/replication/reset"))
        .await;
    assert!(reset.status >= 400, "{}", reset.text());
    let diff = admin
        .send(Call::admin("POST", "/buckets/photos/replication/diff"))
        .await;
    assert!(diff.status >= 400, "{}", diff.text());
    admin.get("/buckets/photos/replication/mrf").await.done();
}

#[tokio::test(flavor = "multi_thread")]
async fn remote_targets_that_can_not_be_reached_or_read_are_refused() {
    let admin = with_bucket("bucket-target-bad").await;
    let put = || Call::admin("PUT", "/buckets/photos/replication-targets");
    let target = |endpoint: &str, bucket: &str| {
        let credentials = json!({"accessKey": "remoteaccess", "secretKey": "remote-secret-key-1"});
        json!({"endpoint": endpoint, "targetbucket": bucket, "credentials": credentials, "type": "replication"})
    };
    admin.send(put().body("{not json")).await.refused(400);
    let itself = admin.send(put().json(&target("127.0.0.1:9000", "photos"))).await;
    assert!(itself.status >= 400, "{}", itself.text());
    let unreachable = admin.send(put().json(&target("127.0.0.1:1", "copies"))).await;
    assert!(unreachable.status >= 400, "{}", unreachable.text());
    let unknown = put().query("update", "true").json(&target("127.0.0.1:1", "copies"));
    assert!(admin.send(unknown).await.status >= 400);
    let remove = Call::admin("DELETE", "/buckets/photos/replication-targets").query("arn", "arn:none");
    assert!(admin.send(remove).await.status >= 400);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_exported_metadata_recreates_the_bucket_elsewhere() {
    let source = with_bucket("metadata-source").await;
    let quota = json!({"quota": 2048, "size": 2048, "quotatype": "hard"});
    source
        .send(Call::admin("PUT", "/buckets/photos/quota").json(&quota))
        .await
        .done();
    let zip = source
        .send(Call::admin("GET", "/bucket-metadata").query("bucket", "photos"))
        .await
        .done()
        .body;
    assert!(zip.starts_with(b"PK"));
    let target = Admin::start("metadata-target").await;
    let report = target
        .send(Call::admin("PUT", "/bucket-metadata").body(zip))
        .await
        .done()
        .json();
    assert!(report.to_string().contains("photos"), "{report}");
    let read = target.get("/buckets/photos/quota").await.done().json();
    assert_eq!(read["size"], 2048, "{read}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_export_of_all_buckets_needs_no_name_and_a_bad_import_is_refused() {
    let admin = with_bucket("metadata-all").await;
    let zip = admin.get("/bucket-metadata").await.done().body;
    assert!(zip.starts_with(b"PK"));
    let missing = Call::admin("GET", "/bucket-metadata").query("bucket", "absent");
    assert!(admin.send(missing).await.status >= 400);
    let broken = Call::admin("PUT", "/bucket-metadata").body("no zip at all");
    assert!(admin.send(broken).await.status >= 400);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_user_without_policy_changes_no_bucket() {
    let admin = with_bucket("bucket-denied").await;
    admin.server.add_user("alice", "alice-secret-key-1", None).await;
    let alice = Keys::new("alice", "alice-secret-key-1");
    let paths = [
        "/buckets/photos/quota",
        "/buckets/photos/replication-targets",
        "/bucket-metadata",
        "/tiers",
    ];
    for path in paths {
        admin.send_as(&alice, Call::admin("GET", path)).await.refused(403);
    }
}
