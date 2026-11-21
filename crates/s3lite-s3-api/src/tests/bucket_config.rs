//! The bucket sub-resources: versioning, tagging, policy, lifecycle, CORS, object lock, encryption, notification,
//! replication and the fixed answers (ACL, website, accelerate, payer, logging, location).
use super::{gateway, run, Gateway, Req, Setup};
use base64::Engine as _;
use http::StatusCode;
use sha2::Digest as _;

const VERSIONING_ON: &str = "<VersioningConfiguration><Status>Enabled</Status></VersioningConfiguration>";
const VERSIONING_OFF: &str = "<VersioningConfiguration><Status>Suspended</Status></VersioningConfiguration>";

async fn bucket(gw: &Gateway, stem: &str) -> String {
    let name = gw.bucket_name(stem);
    assert_eq!(Req::put(&name).send(gw).await.status, StatusCode::OK);
    name
}

fn policy_for(bucket: &str, effect: &str, action: &str) -> String {
    format!(
        r#"{{"Version":"2012-10-17","Statement":[{{"Effect":"{effect}","Principal":"*","Action":["{action}"],"Resource":["arn:aws:s3:::{bucket}","arn:aws:s3:::{bucket}/*"]}}]}}"#
    )
}

#[test]
fn versioning_is_switched_on_read_back_and_suspended() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "ver").await;
        let initial = Req::get(&name).query("versioning", "").send(gw).await;
        assert_eq!(initial.status, StatusCode::OK);
        assert!(initial.element("Status").is_none(), "{}", initial.shown());
        let on = Req::put(&name).query("versioning", "").body(VERSIONING_ON).send(gw).await;
        assert_eq!(on.status, StatusCode::OK, "{}", on.shown());
        let state = Req::get(&name).query("versioning", "").send(gw).await;
        assert_eq!(state.element("Status").as_deref(), Some("Enabled"), "{}", state.shown());
        let off = Req::put(&name).query("versioning", "").body(VERSIONING_OFF).send(gw).await;
        assert_eq!(off.status, StatusCode::OK, "{}", off.shown());
        let state = Req::get(&name).query("versioning", "").send(gw).await;
        assert_eq!(state.element("Status").as_deref(), Some("Suspended"));
        let bad = Req::put(&name).query("versioning", "").body("<VersioningConfiguration><Status>Maybe</Status></VersioningConfiguration>").send(gw).await;
        assert_eq!(bad.error_code(), "MalformedXML", "{}", bad.shown());
        let missing = Req::get("no-such-bucket-ver").query("versioning", "").send(gw).await;
        assert_eq!(missing.error_code(), "NoSuchBucket");
    });
}

#[test]
fn excluded_prefixes_of_a_versioned_bucket_come_back_in_the_document() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "verx").await;
        let document = "<VersioningConfiguration><Status>Enabled</Status><ExcludeFolders>true</ExcludeFolders>\
                        <ExcludedPrefixes><Prefix>tmp/</Prefix></ExcludedPrefixes></VersioningConfiguration>";
        let put = Req::put(&name).query("versioning", "").body(document).send(gw).await;
        assert_eq!(put.status, StatusCode::OK, "{}", put.shown());
        let got = Req::get(&name).query("versioning", "").send(gw).await;
        assert!(got.text().contains("<ExcludedPrefixes><Prefix>tmp/</Prefix></ExcludedPrefixes>"), "{}", got.shown());
        assert!(got.text().contains("<ExcludeFolders>true</ExcludeFolders>"), "{}", got.shown());
    });
}

#[test]
fn versioning_cannot_be_suspended_under_object_lock() {
    run(async {
        let gw = gateway().await;
        let name = gw.bucket_name("verlock");
        let created = Req::put(&name).header("x-amz-bucket-object-lock-enabled", "true").send(gw).await;
        assert_eq!(created.status, StatusCode::OK, "{}", created.shown());
        let off = Req::put(&name).query("versioning", "").body(VERSIONING_OFF).send(gw).await;
        assert_eq!(off.error_code(), "InvalidBucketState", "{}", off.shown());
    });
}

#[test]
fn bucket_tags_are_stored_read_and_removed() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "tags").await;
        let missing = Req::get(&name).query("tagging", "").send(gw).await;
        assert_eq!(missing.error_code(), "NoSuchTagSet", "{}", missing.shown());
        let document = "<Tagging><TagSet><Tag><Key>team</Key><Value>storage</Value></Tag></TagSet></Tagging>";
        let put = Req::put(&name).query("tagging", "").body(document).send(gw).await;
        assert_eq!(put.status, StatusCode::OK, "{}", put.shown());
        let got = Req::get(&name).query("tagging", "").send(gw).await;
        assert!(got.text().contains("<Key>team</Key><Value>storage</Value>"), "{}", got.shown());
        let duplicate = "<Tagging><TagSet><Tag><Key>a</Key><Value>1</Value></Tag><Tag><Key>a</Key><Value>2</Value></Tag></TagSet></Tagging>";
        let bad = Req::put(&name).query("tagging", "").body(duplicate).send(gw).await;
        assert_eq!(bad.error_code(), "MalformedXML", "{}", bad.shown());
        let gone = Req::delete(&name).query("tagging", "").send(gw).await;
        assert_eq!(gone.status, StatusCode::NO_CONTENT);
        assert_eq!(Req::get(&name).query("tagging", "").send(gw).await.error_code(), "NoSuchTagSet");
        let nobody = Req::put("no-such-bucket-tags").query("tagging", "").body(document).send(gw).await;
        assert_eq!(nobody.error_code(), "NoSuchBucket");
    });
}

#[test]
fn a_bucket_policy_is_validated_stored_and_judged_for_publicity() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "pol").await;
        assert_eq!(Req::get(&name).query("policy", "").send(gw).await.error_code(), "NoSuchBucketPolicy");
        let status = Req::get(&name).query("policyStatus", "").send(gw).await;
        assert_eq!(status.element("IsPublic").as_deref(), Some("false"), "{}", status.shown());
        let policy = policy_for(&name, "Allow", "s3:*");
        let put = Req::put(&name).query("policy", "").body(policy.clone()).send(gw).await;
        assert_eq!(put.status, StatusCode::NO_CONTENT, "{}", put.shown());
        let got = Req::get(&name).query("policy", "").send(gw).await;
        assert_eq!(got.header("content-type"), "application/json");
        assert!(got.text().contains("s3:*"), "{}", got.shown());
        let status = Req::get(&name).query("policyStatus", "").send(gw).await;
        assert_eq!(status.element("IsPublic").as_deref(), Some("true"), "{}", status.shown());
        assert_eq!(Req::delete(&name).query("policy", "").send(gw).await.status, StatusCode::NO_CONTENT);
        assert_eq!(Req::get(&name).query("policy", "").send(gw).await.error_code(), "NoSuchBucketPolicy");
    });
}

#[test]
fn an_unusable_bucket_policy_is_refused() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "polbad").await;
        let garbage = Req::put(&name).query("policy", "").body("{not json").send(gw).await;
        assert_eq!(garbage.error_code(), "MalformedPolicy", "{}", garbage.shown());
        let foreign = policy_for("another-bucket", "Allow", "s3:GetObject");
        assert_eq!(Req::put(&name).query("policy", "").body(foreign).send(gw).await.error_code(), "MalformedPolicy");
        let versionless = r#"{"Statement":[{"Effect":"Allow","Principal":"*","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::x/*"]}]}"#;
        let refused = Req::put(&name).query("policy", "").body(versionless).send(gw).await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{}", refused.shown());
        let huge = " ".repeat(25 * 1024) + &policy_for(&name, "Allow", "s3:GetObject");
        assert_eq!(Req::put(&name).query("policy", "").body(huge).send(gw).await.error_code(), "PolicyTooLarge");
        assert_eq!(Req::put(&name).query("policy", "").send(gw).await.status, StatusCode::LENGTH_REQUIRED);
    });
}

#[test]
fn a_lifecycle_document_needs_its_digest_and_roundtrips() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "life").await;
        assert_eq!(Req::get(&name).query("lifecycle", "").send(gw).await.error_code(), "NoSuchLifecycleConfiguration");
        let document = "<LifecycleConfiguration><Rule><ID>expire-logs</ID><Status>Enabled</Status><Filter><Prefix>logs/</Prefix></Filter>\
                        <Expiration><Days>3</Days></Expiration></Rule></LifecycleConfiguration>";
        let undigested = Req::put(&name).query("lifecycle", "").body(document).send(gw).await;
        assert_eq!(undigested.error_code(), "MissingContentMD5", "{}", undigested.shown());
        let wrong = Req::put(&name).query("lifecycle", "").header("Content-MD5", "AAAAAAAAAAAAAAAAAAAAAA==").body(document).send(gw).await;
        assert_eq!(wrong.error_code(), "BadDigest", "{}", wrong.shown());
        let put = Req::put(&name).query("lifecycle", "").body(document).with_md5().send(gw).await;
        assert_eq!(put.status, StatusCode::OK, "{}", put.shown());
        let got = Req::get(&name).query("lifecycle", "").send(gw).await;
        assert!(got.text().contains("<ID>expire-logs</ID>") && got.text().contains("<Days>3</Days>"), "{}", got.shown());
        assert!(!got.text().contains("ExpiryUpdatedAt"), "{}", got.shown());
        let invalid = "<LifecycleConfiguration><Rule><ID>r</ID><Status>Enabled</Status></Rule></LifecycleConfiguration>";
        assert_eq!(Req::put(&name).query("lifecycle", "").body(invalid).with_md5().send(gw).await.status, StatusCode::BAD_REQUEST);
        let deleted = Req::delete(&name).query("lifecycle", "").send(gw).await;
        assert_eq!(deleted.status, StatusCode::NO_CONTENT);
    });
}

#[test]
fn a_cors_configuration_is_validated_stored_and_removed() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "cors").await;
        assert_eq!(Req::get(&name).query("cors", "").send(gw).await.error_code(), "NoSuchCORSConfiguration");
        let document = "<CORSConfiguration><CORSRule><AllowedOrigin>https://a.example.com</AllowedOrigin><AllowedMethod>GET</AllowedMethod>\
                        <AllowedHeader>*</AllowedHeader><ExposeHeader>etag</ExposeHeader><MaxAgeSeconds>60</MaxAgeSeconds></CORSRule></CORSConfiguration>";
        assert_eq!(Req::put(&name).query("cors", "").body(document).send(gw).await.error_code(), "MissingContentMD5");
        let put = Req::put(&name).query("cors", "").body(document).with_md5().send(gw).await;
        assert_eq!(put.status, StatusCode::OK, "{}", put.shown());
        let got = Req::get(&name).query("cors", "").send(gw).await;
        assert!(got.text().contains("<AllowedOrigin>https://a.example.com</AllowedOrigin>"), "{}", got.shown());
        let unknown_method = "<CORSConfiguration><CORSRule><AllowedOrigin>*</AllowedOrigin><AllowedMethod>FETCH</AllowedMethod></CORSRule></CORSConfiguration>";
        assert_eq!(Req::put(&name).query("cors", "").body(unknown_method).with_md5().send(gw).await.error_code(), "MalformedXML");
        assert_eq!(Req::put(&name).query("cors", "").with_md5().send(gw).await.status, StatusCode::BAD_REQUEST);
        assert_eq!(Req::delete(&name).query("cors", "").send(gw).await.status, StatusCode::NO_CONTENT);
        assert_eq!(Req::get(&name).query("cors", "").send(gw).await.error_code(), "NoSuchCORSConfiguration");
    });
}

#[test]
fn the_object_lock_configuration_belongs_to_buckets_created_with_it() {
    run(async {
        let gw = gateway().await;
        let plain = bucket(gw, "lockoff").await;
        let document = "<ObjectLockConfiguration><ObjectLockEnabled>Enabled</ObjectLockEnabled><Rule><DefaultRetention><Mode>GOVERNANCE</Mode><Days>1</Days></DefaultRetention></Rule></ObjectLockConfiguration>";
        let refused = Req::put(&plain).query("object-lock", "").body(document).send(gw).await;
        assert_eq!(refused.error_code(), "InvalidBucketState", "{}", refused.shown());
        assert_eq!(Req::get(&plain).query("object-lock", "").send(gw).await.error_code(), "ObjectLockConfigurationNotFoundError");

        let locked = gw.bucket_name("lockon");
        assert_eq!(Req::put(&locked).header("x-amz-bucket-object-lock-enabled", "true").send(gw).await.status, StatusCode::OK);
        let put = Req::put(&locked).query("object-lock", "").body(document).send(gw).await;
        assert_eq!(put.status, StatusCode::OK, "{}", put.shown());
        let got = Req::get(&locked).query("object-lock", "").send(gw).await;
        assert!(got.text().contains("<Mode>GOVERNANCE</Mode>") && got.text().contains("<Days>1</Days>"), "{}", got.shown());
        let both = "<ObjectLockConfiguration><ObjectLockEnabled>Enabled</ObjectLockEnabled><Rule><DefaultRetention><Mode>GOVERNANCE</Mode><Days>1</Days><Years>1</Years></DefaultRetention></Rule></ObjectLockConfiguration>";
        assert_eq!(Req::put(&locked).query("object-lock", "").body(both).send(gw).await.status, StatusCode::BAD_REQUEST);
    });
}

#[test]
fn the_fixed_bucket_answers() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "fixed").await;
        let acl = Req::get(&name).query("acl", "").send(gw).await;
        assert!(acl.text().contains("FULL_CONTROL"), "{}", acl.shown());
        let private = Req::put(&name).query("acl", "").header("x-amz-acl", "private").send(gw).await;
        assert_eq!(private.status, StatusCode::OK, "{}", private.shown());
        let public = Req::put(&name).query("acl", "").header("x-amz-acl", "public-read").send(gw).await;
        assert_eq!(public.error_code(), "NotImplemented");
        let document = "<AccessControlPolicy><Owner><ID>x</ID></Owner><AccessControlList><Grant><Grantee xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" xsi:type=\"CanonicalUser\"><ID>x</ID></Grantee><Permission>FULL_CONTROL</Permission></Grant></AccessControlList></AccessControlPolicy>";
        assert_eq!(Req::put(&name).query("acl", "").body(document).send(gw).await.status, StatusCode::OK);
        let read_only = document.replace("FULL_CONTROL", "READ");
        assert_eq!(Req::put(&name).query("acl", "").body(read_only).send(gw).await.error_code(), "NotImplemented");
        assert_eq!(Req::put(&name).query("acl", "").send(gw).await.status, StatusCode::BAD_REQUEST);
        assert_eq!(Req::get(&name).query("website", "").send(gw).await.error_code(), "NoSuchWebsiteConfiguration");
        assert_eq!(Req::delete(&name).query("website", "").send(gw).await.status, StatusCode::NO_CONTENT);
        assert_eq!(Req::get(&name).query("accelerate", "").send(gw).await.status, StatusCode::OK);
        let payer = Req::get(&name).query("requestPayment", "").send(gw).await;
        assert_eq!(payer.element("Payer").as_deref(), Some("BucketOwner"));
        assert_eq!(Req::get(&name).query("logging", "").send(gw).await.status, StatusCode::OK);
        let location = Req::get(&name).query("location", "").send(gw).await;
        assert_eq!(location.status, StatusCode::OK, "{}", location.shown());
        assert_eq!(Req::get("no-such-bucket-fixed").query("acl", "").send(gw).await.error_code(), "NoSuchBucket");
    });
}

#[test]
fn a_bucket_encryption_configuration_is_stored_and_needs_a_kms() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "enc").await;
        let document = "<ServerSideEncryptionConfiguration><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>AES256</SSEAlgorithm></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>";
        assert_eq!(Req::get(&name).query("encryption", "").send(gw).await.error_code(), "ServerSideEncryptionConfigurationNotFoundError");
        let put = Req::put(&name).query("encryption", "").body(document).send(gw).await;
        assert_eq!(put.status, StatusCode::OK, "{}", put.shown());
        let got = Req::get(&name).query("encryption", "").send(gw).await;
        assert_eq!(got.element("SSEAlgorithm").as_deref(), Some("AES256"), "{}", got.shown());
        let broken = "<ServerSideEncryptionConfiguration><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>ROT13</SSEAlgorithm></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>";
        assert_eq!(Req::put(&name).query("encryption", "").body(broken).send(gw).await.error_code(), "MalformedXML");
        assert_eq!(Req::delete(&name).query("encryption", "").send(gw).await.status, StatusCode::NO_CONTENT);

        let bare = Gateway::start(Setup::bare()).await;
        let other = bucket(&bare, "encbare").await;
        let refused = Req::put(&other).query("encryption", "").body(document).send(&bare).await;
        assert_eq!(refused.error_code(), "NotImplemented", "{}", refused.shown());
    });
}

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
