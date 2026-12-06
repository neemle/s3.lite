//! A bucket that replicates to a second server: the objects and deletes that reach the target, and the reads and tagging calls
//! that go to the target for an object the source does not hold.
use super::remote::Pair;
use super::Req;
use http::StatusCode;

const TAGS: &str = "<Tagging><TagSet><Tag><Key>k</Key><Value>v</Value></Tag></TagSet></Tagging>";

#[test]
fn an_object_and_its_delete_reach_the_target() {
    super::run(async {
        let pair = Pair::start("repl").await;
        let put = Req::put(&pair.key("doc.txt")).header("x-amz-meta-owner", "alice").header("x-amz-tagging", "k=v").body("replicated data").send(pair.source).await;
        assert_eq!(put.status, StatusCode::OK, "{}", put.shown());
        assert_eq!(put.header("x-amz-replication-status"), "", "a put answers before the replication");
        pair.wait_for_status("doc.txt", "COMPLETED").await;
        let copy = Req::get(&pair.remote_key("doc.txt")).send(pair.remote.gateway).await;
        assert_eq!(copy.body.as_ref(), b"replicated data", "{}", copy.shown());
        assert_eq!(copy.header("x-amz-meta-owner"), "alice");
        assert_eq!(copy.header("x-amz-replication-status"), "REPLICA");
        let deleted = Req::delete(&pair.key("doc.txt")).send(pair.source).await;
        assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{}", deleted.shown());
        assert_eq!(deleted.header("x-amz-delete-marker"), "true");
        let mut gone = Req::get(&pair.remote_key("doc.txt")).send(pair.remote.gateway).await;
        for _ in 0..200 {
            if gone.status == StatusCode::NOT_FOUND {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            gone = Req::get(&pair.remote_key("doc.txt")).send(pair.remote.gateway).await;
        }
        assert_eq!(gone.status, StatusCode::NOT_FOUND, "the delete marker reached the target: {}", gone.shown());
    });
}

#[test]
fn an_object_the_source_does_not_hold_is_read_from_the_target() {
    super::run(async {
        let pair = Pair::start("proxy").await;
        let stored = Req::put(&pair.remote_key("only-there.txt")).header("x-amz-tagging", "k=v").body("held by the target").send(pair.remote.gateway).await;
        assert_eq!(stored.status, StatusCode::OK, "{}", stored.shown());
        let got = Req::get(&pair.key("only-there.txt")).send(pair.source).await;
        assert_eq!(got.status, StatusCode::OK, "{}", got.shown());
        assert_eq!(got.body.as_ref(), b"held by the target");
        let head = Req::head(&pair.key("only-there.txt")).send(pair.source).await;
        assert_eq!(head.status, StatusCode::OK, "{}", head.shown());
        assert_eq!(head.header("content-length"), "18");
        let ranged = Req::get(&pair.key("only-there.txt")).header("Range", "bytes=0-3").send(pair.source).await;
        assert_eq!(ranged.status, StatusCode::PARTIAL_CONTENT, "{}", ranged.shown());
        assert_eq!(ranged.body.as_ref(), b"held");
        let tags = Req::get(&pair.key("only-there.txt")).query("tagging", "").send(pair.source).await;
        assert_eq!(tags.status, StatusCode::OK, "{}", tags.shown());
        assert!(tags.text().contains("<Key>k</Key>"), "{}", tags.shown());
        let tagged = Req::put(&pair.key("only-there.txt")).query("tagging", "").body(TAGS).send(pair.source).await;
        assert_eq!(tagged.status, StatusCode::OK, "{}", tagged.shown());
        assert_eq!(tagged.header("x-s3lite-tagging-proxied"), "true");
        let untagged = Req::delete(&pair.key("only-there.txt")).query("tagging", "").send(pair.source).await;
        assert!(untagged.status.is_success(), "{}", untagged.shown());
        let absent = Req::get(&pair.key("nowhere.txt")).send(pair.source).await;
        assert_eq!(absent.error_code(), "NoSuchKey", "{}", absent.shown());
        assert_eq!(Req::head(&pair.key("nowhere.txt")).send(pair.source).await.status, StatusCode::NOT_FOUND);
        assert_eq!(Req::get(&pair.key("nowhere.txt")).query("tagging", "").send(pair.source).await.error_code(), "NoSuchKey");
        assert_eq!(Req::put(&pair.key("nowhere.txt")).query("tagging", "").body(TAGS).send(pair.source).await.error_code(), "NoSuchKey");
    });
}

#[test]
fn a_deleted_version_and_a_removed_delete_marker_are_purged_on_the_target() {
    super::run(async {
        let pair = Pair::start("purge").await;
        let first = Req::put(&pair.key("k")).body("first").send(pair.source).await;
        let first_version = first.header("x-amz-version-id").to_string();
        assert!(!first_version.is_empty());
        let second = Req::put(&pair.key("k")).body("second").send(pair.source).await;
        let second_version = second.header("x-amz-version-id").to_string();
        pair.wait_for_status("k", "COMPLETED").await;
        pair.wait_for_remote("k", &first_version, StatusCode::OK).await;
        let purged = Req::delete(&pair.key("k")).query("versionId", &first_version).send(pair.source).await;
        assert_eq!(purged.status, StatusCode::NO_CONTENT, "{}", purged.shown());
        assert_eq!(purged.header("x-amz-version-id"), first_version);
        pair.wait_for_remote("k", &first_version, StatusCode::NOT_FOUND).await;
        let marker = Req::delete(&pair.key("k")).send(pair.source).await;
        let marker_version = marker.header("x-amz-version-id").to_string();
        assert_eq!(marker.header("x-amz-delete-marker"), "true");
        let hidden = Req::get(&pair.key("k")).send(pair.source).await;
        assert_eq!(hidden.status, StatusCode::NOT_FOUND, "{}", hidden.shown());
        assert_eq!(hidden.header("x-amz-delete-marker"), "true");
        assert_eq!(hidden.header("x-amz-version-id"), marker_version);
        let head = Req::head(&pair.key("k")).query("versionId", &marker_version).send(pair.source).await;
        assert_eq!(head.status, StatusCode::METHOD_NOT_ALLOWED, "{}", head.shown());
        assert_eq!(head.header("x-amz-delete-marker"), "true");
        let removed = Req::delete(&pair.key("k")).query("versionId", &marker_version).send(pair.source).await;
        assert_eq!(removed.status, StatusCode::NO_CONTENT, "{}", removed.shown());
        // a marker whose replication is not done yet is only hidden until the purge has reached the target
        super::remote::eventually("the second version shows again", || async { Req::get(&pair.key("k")).send(pair.source).await.body.as_ref() == b"second" }).await;
        pair.wait_for_remote("k", &second_version, StatusCode::OK).await;
    });
}

#[test]
fn several_objects_are_deleted_in_one_request_and_the_deletes_are_replicated() {
    super::run(async {
        let pair = Pair::start("multi").await;
        assert_eq!(Req::put(&pair.key("a")).body("a").send(pair.source).await.status, StatusCode::OK);
        let b = Req::put(&pair.key("b")).body("b").send(pair.source).await;
        let b_version = b.header("x-amz-version-id").to_string();
        assert_eq!(Req::put(&pair.key("d/")).body("").send(pair.source).await.status, StatusCode::OK);
        pair.wait_for_status("a", "COMPLETED").await;
        pair.wait_for_status("b", "COMPLETED").await;
        pair.wait_for_status("d/", "COMPLETED").await;
        let document = format!(
            "<Delete><Object><Key>a</Key></Object><Object><Key>b</Key><VersionId>{b_version}</VersionId></Object><Object><Key>d/</Key></Object><Object><Key>never-existed</Key></Object></Delete>"
        );
        let deleted = Req::post(&pair.bucket).query("delete", "").body(document).with_md5().send(pair.source).await;
        assert_eq!(deleted.status, StatusCode::OK, "{}", deleted.shown());
        assert!(deleted.text().contains("<DeleteMarker>true</DeleteMarker>"), "{}", deleted.shown());
        assert!(deleted.text().contains(&format!("<VersionId>{b_version}</VersionId>")), "{}", deleted.shown());
        pair.wait_for_remote("b", &b_version, StatusCode::NOT_FOUND).await;
        super::remote::eventually("the delete marker of a reaches the target", || async {
            Req::get(&pair.remote_key("a")).send(pair.remote.gateway).await.status == StatusCode::NOT_FOUND
        })
        .await;
    });
}

#[test]
fn metadata_changes_and_copies_of_a_replicated_object_follow_it_to_the_target() {
    super::run(async {
        let pair = Pair::start("meta").await;
        assert_eq!(Req::put(&pair.key("k")).body("data").send(pair.source).await.status, StatusCode::OK);
        pair.wait_for_status("k", "COMPLETED").await;
        let tagged = Req::put(&pair.key("k")).query("tagging", "").body(TAGS).send(pair.source).await;
        assert_eq!(tagged.status, StatusCode::OK, "{}", tagged.shown());
        super::remote::eventually("the tags reach the target", || async {
            Req::get(&pair.remote_key("k")).query("tagging", "").send(pair.remote.gateway).await.text().contains("<Key>k</Key>")
        })
        .await;
        let copied = Req::put(&pair.key("copy")).header("x-amz-copy-source", &format!("/{}/k", pair.bucket)).send(pair.source).await;
        assert_eq!(copied.status, StatusCode::OK, "{}", copied.shown());
        assert_eq!(copied.header("x-amz-replication-status"), "", "a copy answers before it is replicated");
        pair.wait_for_status("copy", "COMPLETED").await;
        let upload = Req::post(&pair.key("big")).query("uploads", "").send(pair.source).await;
        let id = upload.element("UploadId").expect("an upload id");
        let part = Req::put(&pair.key("big")).query("partNumber", "1").query("uploadId", &id).body("part one").send(pair.source).await;
        let etag = part.header("etag").to_string();
        let done = Req::post(&pair.key("big"))
            .query("uploadId", &id)
            .body(format!("<CompleteMultipartUpload><Part><PartNumber>1</PartNumber><ETag>{etag}</ETag></Part></CompleteMultipartUpload>"))
            .send(pair.source)
            .await;
        assert_eq!(done.status, StatusCode::OK, "{}", done.shown());
        pair.wait_for_status("big", "COMPLETED").await;
        assert_eq!(Req::get(&pair.remote_key("big")).send(pair.remote.gateway).await.body.as_ref(), b"part one");
        let untagged = Req::delete(&pair.key("k")).query("tagging", "").send(pair.source).await;
        assert_eq!(untagged.status, StatusCode::NO_CONTENT, "{}", untagged.shown());
    });
}

#[test]
fn a_target_that_fails_is_reported_for_what_the_source_does_not_hold() {
    super::run(async {
        let pair = Pair::start("proxy-fails").await;
        let faults = pair.remote.gateway.faulty.clone().expect("a faulty target");
        let stored = Req::put(&pair.remote_key("there.txt")).body("held by the target").send(pair.remote.gateway).await;
        assert_eq!(stored.status, StatusCode::OK, "{}", stored.shown());
        // each failing call of the target makes the source retry for a while: what can go on together does
        let key = pair.key("there.txt");
        faults.fail("get_object_n_info");
        let (read, tags_failed) = tokio::join!(Req::get(&key).send(pair.source), async {
            // another call of the target fails meanwhile
            faults.fail("get_object_tags");
            Req::get(&key).query("tagging", "").send(pair.source).await
        });
        // a read that the target could not serve is the miss of the source
        assert_eq!(read.error_code(), "NoSuchKey", "{}", read.shown());
        assert_eq!(tags_failed.status, StatusCode::INTERNAL_SERVER_ERROR, "{}", tags_failed.shown());
        faults.heal("get_object_n_info");
        faults.heal("get_object_tags");
        for method in ["get_object_info", "put_object_tags", "delete_object_tags"] {
            faults.fail(method);
        }
        let (read, head, tagged, untagged) = tokio::join!(
            Req::get(&key).send(pair.source),
            Req::head(&key).send(pair.source),
            Req::put(&key).query("tagging", "").body(TAGS).send(pair.source),
            Req::delete(&key).query("tagging", "").send(pair.source),
        );
        for (what, reply) in [("get", read), ("head", head), ("put tagging", tagged), ("delete tagging", untagged)] {
            assert_eq!(reply.status, StatusCode::INTERNAL_SERVER_ERROR, "{what}: {}", reply.shown());
        }
        for method in ["get_object_info", "put_object_tags", "delete_object_tags"] {
            faults.heal(method);
        }
        // a caller that may not read the object is not served from the target either
        let (access, secret) = super::access::user_with_document(
            pair.source,
            "proxy-writer",
            &format!(r#"{{"Version":"2012-10-17","Statement":[{{"Effect":"Allow","Action":["s3:PutObject"],"Resource":["arn:aws:s3:::{}/*"]}}]}}"#, pair.bucket),
        )
        .await;
        let refused = Req::get(&pair.key("there.txt")).user(&access, &secret).send(pair.source).await;
        assert_eq!(refused.error_code(), "AccessDenied", "{}", refused.shown());
        let refused_tags = Req::get(&pair.key("there.txt")).query("tagging", "").user(&access, &secret).send(pair.source).await;
        assert_eq!(refused_tags.error_code(), "AccessDenied", "{}", refused_tags.shown());
        let refused_tagging = Req::put(&pair.key("there.txt")).query("tagging", "").body(TAGS).user(&access, &secret).send(pair.source).await;
        assert_eq!(refused_tagging.error_code(), "AccessDenied", "{}", refused_tagging.shown());
    });
}

#[test]
fn a_bucket_without_a_replication_target_proxies_nothing() {
    super::run(async {
        let pair = Pair::start("no-proxy").await;
        // a request that is itself a proxied one is not proxied again
        let stored = Req::put(&pair.remote_key("there.txt")).body("held by the target").send(pair.remote.gateway).await;
        assert_eq!(stored.status, StatusCode::OK);
        let again = Req::get(&pair.key("there.txt")).header("x-s3lite-source-proxy-request", "true").send(pair.source).await;
        assert_eq!(again.error_code(), "NoSuchKey", "{}", again.shown());
        let marked = Req::head(&pair.key("there.txt")).header("x-s3lite-source-proxy-request", "true").send(pair.source).await;
        assert_eq!(marked.status, StatusCode::NOT_FOUND, "{}", marked.shown());
        // the replication configuration is read back and removed with its targets
        let config = Req::get(&pair.bucket).query("replication", "").send(pair.source).await;
        assert_eq!(config.status, StatusCode::OK, "{}", config.shown());
        assert!(config.text().contains("<Status>Enabled</Status>") && config.text().contains(&pair.arn), "{}", config.shown());
        let removed = Req::delete(&pair.bucket).query("replication", "").send(pair.source).await;
        assert_eq!(removed.status, StatusCode::NO_CONTENT, "{}", removed.shown());
        let gone = Req::get(&pair.bucket).query("replication", "").send(pair.source).await;
        assert_eq!(gone.error_code(), "ReplicationConfigurationNotFoundError", "{}", gone.shown());
        let unproxied = Req::get(&pair.key("there.txt")).send(pair.source).await;
        assert_eq!(unproxied.error_code(), "NoSuchKey", "{}", unproxied.shown());
    });
}
