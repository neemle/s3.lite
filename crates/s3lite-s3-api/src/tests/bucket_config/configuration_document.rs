use base64::Engine as _;
use sha2::Digest as _;
use crate::tests::{Gateway, Req, Setup, gateway, run};
use http::StatusCode;
use crate::tests::bucket_config::constants::VERSIONING_ON;
use crate::tests::bucket_config::bucket_stored::bucket;

#[test]
fn the_notification_configuration_names_only_known_targets() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "notif").await;
        let empty = Req::get(&name).query("notification", "").send(gw).await;
        assert_eq!(empty.status, StatusCode::OK, "{}", empty.shown());
        let unknown = "<NotificationConfiguration><QueueConfiguration><Queue>arn:minio:sqs::1:webhook</Queue><Event>s3:ObjectCreated:*</Event></QueueConfiguration></NotificationConfiguration>";
        let refused = Req::put(&name).query("notification", "").body(unknown).send(gw).await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{}", refused.shown());
        let blank = Req::put(&name).query("notification", "").body("<NotificationConfiguration></NotificationConfiguration>").send(gw).await;
        assert_eq!(blank.status, StatusCode::OK, "{}", blank.shown());
    });
}

#[test]
fn replication_needs_versioning_and_a_valid_document() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "repl").await;
        let document = "<ReplicationConfiguration><Role>arn:minio:replication::id:dest</Role><Rule><ID>r</ID><Status>Enabled</Status><Priority>1</Priority><DeleteMarkerReplication><Status>Disabled</Status></DeleteMarkerReplication><Filter><Prefix></Prefix></Filter><Destination><Bucket>arn:minio:replication::id:dest</Bucket></Destination></Rule></ReplicationConfiguration>";
        let unversioned = Req::put(&name).query("replication", "").body(document).send(gw).await;
        assert_eq!(unversioned.error_code(), "InvalidRequest", "{}", unversioned.shown());
        assert_eq!(Req::put(&name).query("versioning", "").body(VERSIONING_ON).send(gw).await.status, StatusCode::OK);
        let unknown_target = Req::put(&name).query("replication", "").body(document).send(gw).await;
        assert!(unknown_target.status.is_client_error(), "{}", unknown_target.shown());
        assert_eq!(Req::get(&name).query("replication", "").send(gw).await.error_code(), "ReplicationConfigurationNotFoundError");
        let deleted = Req::delete(&name).query("replication", "").send(gw).await;
        assert_eq!(deleted.status, StatusCode::NOT_FOUND, "{}", deleted.shown());
    });
}

#[test]
fn a_bucket_default_key_has_to_exist_in_the_kms() {
    run(async {
        let gw = gateway().await;
        let name = gw.bucket_name("kmsconfig");
        assert_eq!(Req::put(&name).send(gw).await.status, StatusCode::OK);
        let document = |key: &str| {
            format!("<ServerSideEncryptionConfiguration><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>aws:kms</SSEAlgorithm><KMSMasterKeyID>{key}</KMSMasterKeyID></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>")
        };
        let known = Req::put(&name).query("encryption", "").body(document("gateway-key")).send(gw).await;
        assert_eq!(known.status, StatusCode::OK, "{}", known.shown());
        let stored = Req::get(&name).query("encryption", "").send(gw).await;
        assert!(stored.text().contains("<KMSMasterKeyID>gateway-key</KMSMasterKeyID>"), "{}", stored.shown());
        let unknown = Req::put(&name).query("encryption", "").body(document("no-such-key")).send(gw).await;
        assert_eq!(unknown.error_code(), "KMS.NotFoundException", "{}", unknown.shown());
        let kept = Req::get(&name).query("encryption", "").send(gw).await;
        assert!(kept.text().contains("gateway-key"), "a refused document changes nothing: {}", kept.shown());
    });
}

#[test]
fn a_lifecycle_configuration_is_replaced_by_the_next_one() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "lifecycle-replace").await;
        let rule = |id: &str, prefix: &str, days: u32| {
            format!("<LifecycleConfiguration><Rule><ID>{id}</ID><Status>Enabled</Status><Filter><Prefix>{prefix}</Prefix></Filter><Expiration><Days>{days}</Days></Expiration></Rule></LifecycleConfiguration>")
        };
        let first = Req::put(&name).query("lifecycle", "").body(rule("first", "a/", 1)).with_md5().send(gw).await;
        assert_eq!(first.status, StatusCode::OK, "{}", first.shown());
        let same = Req::put(&name).query("lifecycle", "").body(rule("first", "a/", 2)).with_md5().send(gw).await;
        assert_eq!(same.status, StatusCode::OK, "a rule that keeps its expiry: {}", same.shown());
        let other = Req::put(&name).query("lifecycle", "").body(rule("second", "b/", 3)).with_md5().send(gw).await;
        assert_eq!(other.status, StatusCode::OK, "a rule that is dropped for another: {}", other.shown());
        let stored = Req::get(&name).query("lifecycle", "").send(gw).await;
        assert!(stored.text().contains("<ID>second</ID>") && !stored.text().contains("<ID>first</ID>"), "{}", stored.shown());
        let empty = Req::put(&name).query("lifecycle", "").with_md5().send(gw).await;
        assert!(empty.status.is_client_error(), "{}", empty.shown());
    });
}

#[test]
fn a_configuration_document_is_checked_against_the_digest_the_request_promises() {
    run(async {
        let gw = gateway().await;
        let name = gw.bucket_name("digests");
        assert_eq!(Req::put(&name).send(gw).await.status, StatusCode::OK);
        let document = "<CORSConfiguration><CORSRule><AllowedOrigin>*</AllowedOrigin><AllowedMethod>GET</AllowedMethod></CORSRule></CORSConfiguration>";
        let digest = |body: &str| base64::engine::general_purpose::STANDARD.encode(sha2::Sha256::digest(body.as_bytes()));
        let put = |header: &str, value: &str| Req::put(&name).query("cors", "").header(header, value).body(document);
        let matching = put("x-amz-checksum-sha256", &digest(document)).send(gw).await;
        assert_eq!(matching.status, StatusCode::OK, "{}", matching.shown());
        let wrong = put("x-amz-checksum-sha256", &digest("another document")).send(gw).await;
        assert_eq!(wrong.error_code(), "BadDigest", "{}", wrong.shown());
        let not_base64 = put("Content-MD5", "this is not base64!").send(gw).await;
        assert_eq!(not_base64.error_code(), "MissingContentMD5", "{}", not_base64.shown());
        let unknown_algorithm = put("x-amz-sdk-checksum-algorithm", "SHA256").send(gw).await;
        assert_eq!(unknown_algorithm.error_code(), "MissingContentMD5", "{}", unknown_algorithm.shown());
        let none = Req::put(&name).query("cors", "").body(document).send(gw).await;
        assert_eq!(none.error_code(), "MissingContentMD5", "{}", none.shown());
        // a checksum value that is no checksum is no digest
        let malformed = put("x-amz-checksum-sha256", "not-a-checksum").send(gw).await;
        assert_eq!(malformed.error_code(), "MissingContentMD5", "{}", malformed.shown());
    });
}
