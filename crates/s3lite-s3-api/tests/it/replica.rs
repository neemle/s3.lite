//! A peer that replicates into this server: the internal headers are honoured only for a signed caller that may replicate,
//! and a client cannot claim them.
use super::{gateway, run, Gateway, Req};
use http::StatusCode;

async fn versioned(gw: &Gateway, stem: &str) -> String {
    let name = gw.bucket_name(stem);
    assert_eq!(Req::put(&name).send(gw).await.status, StatusCode::OK);
    let on = Req::put(&name).query("versioning", "").body("<VersioningConfiguration><Status>Enabled</Status></VersioningConfiguration>").send(gw).await;
    assert_eq!(on.status, StatusCode::OK, "{}", on.shown());
    name
}

#[test]
fn a_trusted_peer_writes_a_replica_with_the_source_times_and_status() {
    run(async {
        let gw = gateway().await;
        let name = versioned(gw, "replica").await;
        let target = format!("{name}/obj");
        let put = Req::put(&target)
            .header("X-S3lite-Source-Replication-Request", "true")
            .header("X-Amz-Bucket-Replication-Status", "REPLICA")
            .header("X-S3lite-Source-Mtime", "2020-01-02T03:04:05.000000006Z")
            .header("X-S3lite-Source-Etag", "5eb63bbbe01eeed093cb22bb8f5acdc3")
            .body("hello world")
            .send(gw)
            .await;
        assert_eq!(put.status, StatusCode::OK, "{}", put.shown());
        let head = Req::head(&target).send(gw).await;
        assert!(head.header("last-modified").contains("2020"), "the replica keeps the source time: {}", head.header("last-modified"));
        let tagged = Req::put(&target)
            .query("tagging", "")
            .header("X-S3lite-Source-Replication-Request", "true")
            .header("X-S3lite-Source-Replication-Tagging-Timestamp", "2021-01-02T03:04:05.000000006Z")
            .body("<Tagging><TagSet><Tag><Key>a</Key><Value>1</Value></Tag></TagSet></Tagging>")
            .send(gw)
            .await;
        assert_eq!(tagged.status, StatusCode::OK, "{}", tagged.shown());
    });
}

#[test]
fn a_client_without_the_replication_permission_cannot_claim_a_replica() {
    run(async {
        let gw = gateway().await;
        let name = versioned(gw, "replicadeny").await;
        let target = format!("{name}/obj");
        // an anonymous caller may never replicate
        let policy = format!(
            r#"{{"Version":"2012-10-17","Statement":[{{"Effect":"Allow","Principal":"*","Action":["s3:PutObject"],"Resource":["arn:aws:s3:::{name}/*"]}}]}}"#
        );
        assert_eq!(Req::put(&name).query("policy", "").body(policy).send(gw).await.status, StatusCode::NO_CONTENT);
        let anonymous = Req::put(&target)
            .anonymous()
            .header("X-S3lite-Source-Replication-Request", "true")
            .header("X-Amz-Bucket-Replication-Status", "REPLICA")
            .header("X-S3lite-Source-Mtime", "2020-01-02T03:04:05.000000006Z")
            .body("claim")
            .send(gw)
            .await;
        assert!(anonymous.status == StatusCode::FORBIDDEN || anonymous.status == StatusCode::OK, "{}", anonymous.shown());
        if anonymous.status == StatusCode::OK {
            let stored = Req::head(&target).send(gw).await;
            assert!(!stored.header("last-modified").contains("2020"), "the claim of a replica was dropped: {:?}", stored.headers);
        }
        // a marker that is not exactly "true" is no marker
        let marker = Req::put(&format!("{name}/other")).header("X-S3lite-Source-Replication-Request", "yes").body("x").send(gw).await;
        assert_eq!(marker.status, StatusCode::OK, "{}", marker.shown());
        let probe = Req::put(&format!("{name}/probe")).header("X-S3lite-Source-Replication-Check", "true").body("x").send(gw).await;
        assert!(probe.status.is_client_error(), "a replication check writes nothing: {}", probe.shown());
    });
}

#[test]
fn a_trusted_peer_deletes_with_a_replicated_delete_marker() {
    run(async {
        let gw = gateway().await;
        let name = versioned(gw, "replicadel").await;
        let target = format!("{name}/obj");
        assert_eq!(Req::put(&target).body("data").send(gw).await.status, StatusCode::OK);
        let marker = Req::delete(&target)
            .header("X-S3lite-Source-Replication-Request", "true")
            .header("X-S3lite-Source-DeleteMarker", "true")
            .header("X-S3lite-Source-Mtime", "2022-01-02T03:04:05.000000006Z")
            .send(gw)
            .await;
        assert!(marker.status.is_success(), "{}", marker.shown());
        let check = Req::delete(&target).header("X-S3lite-Source-Replication-Check", "true").send(gw).await;
        assert!(check.status.is_client_error(), "a replication check deletes nothing: {}", check.shown());
    });
}
