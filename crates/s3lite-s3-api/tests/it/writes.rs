//! Writes under conditions: the preconditions of a PUT (against the stored object, a delete marker, a replica that is stored
//! already), the encryption headers that cannot go together, and the browser form in its less common fields.
use super::{gateway, run, Gateway, Req, Setup};
use base64::Engine as _;
use http::StatusCode;
use md5::Digest as _;

async fn bucket(gw: &Gateway, stem: &str) -> String {
    let name = gw.bucket_name(stem);
    assert_eq!(Req::put(&name).send(gw).await.status, StatusCode::OK);
    name
}

async fn versioned(gw: &Gateway, stem: &str) -> String {
    let name = bucket(gw, stem).await;
    let on = Req::put(&name).query("versioning", "").body("<VersioningConfiguration><Status>Enabled</Status></VersioningConfiguration>").send(gw).await;
    assert_eq!(on.status, StatusCode::OK, "{}", on.shown());
    name
}

#[test]
fn a_put_with_a_precondition_is_judged_against_the_stored_object() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "conditions").await;
        let target = format!("{name}/obj");
        let absent = Req::put(&target).header("If-None-Match", "*").body("first").send(gw).await;
        assert_eq!(absent.status, StatusCode::OK, "a key that is not there satisfies the condition: {}", absent.shown());
        let etag = absent.header("etag").to_string();
        let taken = Req::put(&target).header("If-None-Match", "*").body("second").send(gw).await;
        assert_eq!(taken.status, StatusCode::PRECONDITION_FAILED, "{}", taken.shown());
        assert_eq!(taken.header("etag"), etag, "the refusal names the object that is stored");
        assert!(!taken.header("last-modified").is_empty());
        let same = Req::put(&target).header("If-None-Match", &etag).body("second").send(gw).await;
        assert_eq!(same.status, StatusCode::PRECONDITION_FAILED, "{}", same.shown());
        let other = Req::put(&target).header("If-None-Match", "\"another\"").body("second").send(gw).await;
        assert_eq!(other.status, StatusCode::OK, "{}", other.shown());
        let current = Req::head(&target).send(gw).await.header("etag").to_string();
        let wrong = Req::put(&target).header("If-Match", "\"another\"").body("third").send(gw).await;
        assert_eq!(wrong.status, StatusCode::PRECONDITION_FAILED, "{}", wrong.shown());
        let right = Req::put(&target).header("If-Match", &current).body("third").send(gw).await;
        assert_eq!(right.status, StatusCode::OK, "{}", right.shown());
        let missing = Req::put(&format!("{name}/never")).header("If-Match", "*").body("x").send(gw).await;
        assert_eq!(missing.error_code(), "NoSuchKey", "a key that is not there cannot match: {}", missing.shown());
        // a delete marker on top is no object: the condition holds
        let versions = versioned(gw, "conditions-marker").await;
        let key = format!("{versions}/obj");
        assert_eq!(Req::put(&key).body("v1").send(gw).await.status, StatusCode::OK);
        assert_eq!(Req::delete(&key).send(gw).await.status, StatusCode::NO_CONTENT);
        let after_marker = Req::put(&key).header("If-None-Match", "*").body("v2").send(gw).await;
        assert_eq!(after_marker.status, StatusCode::OK, "{}", after_marker.shown());
        // the same conditions on the creation of an upload and on its completion
        let created = Req::post(&format!("{name}/obj")).query("uploads", "").header("If-None-Match", "*").send(gw).await;
        assert_eq!(created.status, StatusCode::PRECONDITION_FAILED, "{}", created.shown());
        let started = Req::post(&format!("{name}/upload")).query("uploads", "").header("If-None-Match", "*").send(gw).await;
        assert_eq!(started.status, StatusCode::OK, "{}", started.shown());
        let id = started.element("UploadId").expect("an upload id");
        let part = Req::put(&format!("{name}/upload")).query("partNumber", "1").query("uploadId", &id).body("part").send(gw).await;
        let document = format!("<CompleteMultipartUpload><Part><PartNumber>1</PartNumber><ETag>{}</ETag></Part></CompleteMultipartUpload>", part.header("etag"));
        let taken = Req::put(&format!("{name}/upload")).body("someone was faster").send(gw).await;
        assert_eq!(taken.status, StatusCode::OK);
        let refused = Req::post(&format!("{name}/upload")).query("uploadId", &id).header("If-None-Match", "*").body(document.clone()).send(gw).await;
        assert_eq!(refused.status, StatusCode::PRECONDITION_FAILED, "{}", refused.shown());
        let wrong_match = Req::post(&format!("{name}/upload")).query("uploadId", &id).header("If-Match", "\"nothing\"").body(document.clone()).send(gw).await;
        assert_eq!(wrong_match.status, StatusCode::PRECONDITION_FAILED, "{}", wrong_match.shown());
        let current = Req::head(&format!("{name}/upload")).send(gw).await.header("etag").to_string();
        let right_match = Req::post(&format!("{name}/upload")).query("uploadId", &id).header("If-Match", &current).body(document).send(gw).await;
        assert_eq!(right_match.status, StatusCode::OK, "{}", right_match.shown());
        // a checksum algorithm that does not exist
        let strange = Req::post(&format!("{name}/strange")).query("uploads", "").header("x-amz-checksum-algorithm", "BOGUS").send(gw).await;
        assert!(strange.status.is_client_error(), "{}", strange.shown());
    });
}

#[test]
fn a_replica_that_is_stored_already_is_not_written_again() {
    run(async {
        let gw = gateway().await;
        let name = versioned(gw, "stored-replica").await;
        let target = format!("{name}/obj");
        let version = "6f1a2b3c-4d5e-4f60-8a7b-9c0d1e2f3a4b";
        let md5 = hex::encode(md5::Md5::digest(b"replicated"));
        let replica = |when: &str| {
            Req::put(&target)
                .query("versionId", version)
                .header("X-S3lite-Source-Replication-Request", "true")
                .header("X-Amz-Bucket-Replication-Status", "REPLICA")
                .header("X-S3lite-Source-Mtime", when)
                .header("X-S3lite-Source-Etag", &md5)
                .body("replicated")
        };
        let first = replica("2020-01-02T03:04:05.000000006Z").send(gw).await;
        assert_eq!(first.status, StatusCode::OK, "{}", first.shown());
        let again = replica("2020-01-02T03:04:05.000000006Z").send(gw).await;
        assert_eq!(again.status, StatusCode::PRECONDITION_FAILED, "{}", again.shown());
    });
}

fn customer_headers(byte: u8) -> Vec<(&'static str, String)> {
    let key = [byte; 32];
    vec![
        ("x-amz-server-side-encryption-customer-algorithm", "AES256".to_string()),
        ("x-amz-server-side-encryption-customer-key", base64::engine::general_purpose::STANDARD.encode(key)),
        ("x-amz-server-side-encryption-customer-key-md5", base64::engine::general_purpose::STANDARD.encode(md5::Md5::digest(key))),
    ]
}

#[test]
fn encryption_headers_that_cannot_go_together_or_travel_in_the_clear_are_refused() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "bad-sse").await;
        let target = format!("{name}/obj");
        let mut copy_source = Req::put(&target).body("x");
        for (header, value) in customer_headers(1) {
            copy_source = copy_source.header(header, &value).header(&header.replace("server-side-encryption-customer", "copy-source-server-side-encryption-customer"), &value);
        }
        let refused = copy_source.send(gw).await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{}", refused.shown());
        let mut both = Req::put(&target).header("x-amz-server-side-encryption", "AES256").body("x");
        for (header, value) in customer_headers(1) {
            both = both.header(header, &value);
        }
        let incompatible = both.send(gw).await;
        assert_eq!(incompatible.status, StatusCode::BAD_REQUEST, "{}", incompatible.shown());
        // a customer key over a connection that is not TLS
        let plain = Gateway::start(Setup::bare()).await;
        let bare = bucket(&plain, "no-tls").await;
        let mut insecure = Req::put(&format!("{bare}/obj")).body("x");
        for (header, value) in customer_headers(1) {
            insecure = insecure.header(header, &value);
        }
        let reply = insecure.send(&plain).await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{}", reply.shown());
        assert_eq!(reply.error_code(), "InvalidRequest", "{}", reply.shown());
    });
}

#[test]
fn a_body_that_does_not_match_its_declared_digest_is_refused_as_aws_does() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "bad-digest").await;
        let wrong = "0".repeat(64);
        let put = Req::put(&format!("{name}/obj")).header("x-amz-content-sha256", &wrong).body("a body").send(gw).await;
        assert_eq!(put.status, StatusCode::BAD_REQUEST, "{}", put.shown());
        assert_eq!(put.error_code(), "XAmzContentSHA256Mismatch", "{}", put.shown());
        let md5 = Req::put(&format!("{name}/obj")).header("Content-MD5", "AAAAAAAAAAAAAAAAAAAAAA==").body("a body").send(gw).await;
        assert_eq!(md5.error_code(), "BadDigest", "{}", md5.shown());
        let created = Req::post(&format!("{name}/mp")).query("uploads", "").send(gw).await;
        let id = created.element("UploadId").expect("an upload id");
        let part = Req::put(&format!("{name}/mp")).query("partNumber", "1").query("uploadId", &id).header("x-amz-content-sha256", &wrong).body("a part").send(gw).await;
        assert_eq!(part.error_code(), "XAmzContentSHA256Mismatch", "{}", part.shown());
        let checksum = Req::put(&format!("{name}/obj")).header("x-amz-checksum-sha256", "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=").body("a body").send(gw).await;
        assert_eq!(checksum.error_code(), "XAmzContentChecksumMismatch", "{}", checksum.shown());
        let absent = Req::get(&format!("{name}/obj")).send(gw).await;
        assert_eq!(absent.status, StatusCode::NOT_FOUND, "nothing was stored: {}", absent.shown());
    });
}
