//! The configuration operations with the documents and the states they refuse: every one of them answers a whole error document.
use super::{Gateway, Req, gateway, run};
use http::StatusCode;

const LIFECYCLE_BAD_DAYS: &str = "<LifecycleConfiguration><Rule><ID>r</ID><Status>Enabled</Status><Filter><Prefix>a/</Prefix></Filter><Expiration><Days>-1</Days></Expiration></Rule></LifecycleConfiguration>";
const LIFECYCLE_NO_ACTION: &str = "<LifecycleConfiguration><Rule><ID>r</ID><Status>Enabled</Status><Filter><Prefix>a/</Prefix></Filter></Rule></LifecycleConfiguration>";
const LIFECYCLE_TIER: &str = "<LifecycleConfiguration><Rule><ID>r</ID><Status>Enabled</Status><Filter><Prefix>a/</Prefix></Filter><Transition><Days>1</Days><StorageClass>NOSUCHTIER</StorageClass></Transition></Rule></LifecycleConfiguration>";
const LIFECYCLE_ONE: &str = "<LifecycleConfiguration><Rule><ID>keep</ID><Status>Enabled</Status><Filter><Prefix>a/</Prefix></Filter><Expiration><Days>3</Days></Expiration></Rule><Rule><ID>other</ID><Status>Enabled</Status><Filter><Prefix>b/</Prefix></Filter><NoncurrentVersionExpiration><NoncurrentDays>2</NoncurrentDays></NoncurrentVersionExpiration></Rule></LifecycleConfiguration>";
const LIFECYCLE_WITHOUT_EXPIRY: &str = "<LifecycleConfiguration><Rule><ID>other</ID><Status>Enabled</Status><Filter><Prefix>b/</Prefix></Filter><NoncurrentVersionExpiration><NoncurrentDays>2</NoncurrentDays></NoncurrentVersionExpiration></Rule></LifecycleConfiguration>";
const LIFECYCLE_RENAMED: &str = "<LifecycleConfiguration><Rule><ID>keep</ID><Status>Enabled</Status><Filter><Prefix>a/</Prefix></Filter><NoncurrentVersionExpiration><NoncurrentDays>2</NoncurrentDays></NoncurrentVersionExpiration></Rule></LifecycleConfiguration>";
const CORS_NO_RULE: &str = "<CORSConfiguration></CORSConfiguration>";
const CORS_BAD_METHOD: &str = "<CORSConfiguration><CORSRule><AllowedOrigin>*</AllowedOrigin><AllowedMethod>FETCH</AllowedMethod></CORSRule></CORSConfiguration>";
const CORS_TWO_ORIGINS: &str = "<CORSConfiguration><CORSRule><AllowedOrigin>http://a.example.com</AllowedOrigin><AllowedOrigin>*</AllowedOrigin><AllowedMethod>GET</AllowedMethod><AllowedMethod>PUT</AllowedMethod><AllowedHeader>*</AllowedHeader><ExposeHeader>x-amz-id-2</ExposeHeader><MaxAgeSeconds>30</MaxAgeSeconds></CORSRule></CORSConfiguration>";
const ENCRYPTION_KMS_UNKNOWN: &str = "<ServerSideEncryptionConfiguration><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>aws:kms</SSEAlgorithm><KMSMasterKeyID>no-such-key-at-all</KMSMasterKeyID></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>";
const ENCRYPTION_KMS_KNOWN: &str = "<ServerSideEncryptionConfiguration><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>aws:kms</SSEAlgorithm><KMSMasterKeyID>gateway-key</KMSMasterKeyID></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>";
const ENCRYPTION_BAD_ALGORITHM: &str = "<ServerSideEncryptionConfiguration><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>ROT13</SSEAlgorithm></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>";
const ENCRYPTION_KEY_WITH_AES: &str = "<ServerSideEncryptionConfiguration><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>AES256</SSEAlgorithm><KMSMasterKeyID>k</KMSMasterKeyID></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>";
const LOCK_BOTH: &str = "<ObjectLockConfiguration><ObjectLockEnabled>Enabled</ObjectLockEnabled><Rule><DefaultRetention><Mode>GOVERNANCE</Mode><Days>1</Days><Years>1</Years></DefaultRetention></Rule></ObjectLockConfiguration>";
const LOCK_PLAIN: &str = "<ObjectLockConfiguration><ObjectLockEnabled>Enabled</ObjectLockEnabled></ObjectLockConfiguration>";
const NOTIFICATION_BAD_ARN: &str = "<NotificationConfiguration><QueueConfiguration><Id>q</Id><Queue>arn:s3lite:sqs::nosuch:webhook</Queue><Event>s3:ObjectCreated:*</Event></QueueConfiguration></NotificationConfiguration>";
const NOTIFICATION_TOPIC: &str = "<NotificationConfiguration><TopicConfiguration><Id>t</Id><Topic>arn:aws:sns:us-east-1:1:t</Topic><Event>s3:ObjectCreated:*</Event></TopicConfiguration></NotificationConfiguration>";
const NOTIFICATION_BAD_EVENT: &str = "<NotificationConfiguration><QueueConfiguration><Id>q</Id><Queue>arn:s3lite:sqs::nosuch:webhook</Queue><Event>s3:Nothing:*</Event></QueueConfiguration></NotificationConfiguration>";
const TAGS_DUPLICATE: &str = "<Tagging><TagSet><Tag><Key>k</Key><Value>v</Value></Tag><Tag><Key>k</Key><Value>w</Value></Tag></TagSet></Tagging>";
const TAGS_BAD_KEY: &str = "<Tagging><TagSet><Tag><Key></Key><Value>v</Value></Tag></TagSet></Tagging>";
const VERSIONING_BAD: &str = "<VersioningConfiguration><Status>Maybe</Status></VersioningConfiguration>";
const VERSIONING_MFA: &str = "<VersioningConfiguration><MfaDelete>Enabled</MfaDelete><Status>Enabled</Status></VersioningConfiguration>";
const VERSIONING_EXCLUDED: &str = "<VersioningConfiguration><Status>Enabled</Status><ExcludedPrefixes><Prefix>tmp/</Prefix></ExcludedPrefixes><ExcludeFolders>true</ExcludeFolders></VersioningConfiguration>";
const VERSIONING_SUSPENDED: &str = "<VersioningConfiguration><Status>Suspended</Status></VersioningConfiguration>";
const VERSIONING_ON: &str = "<VersioningConfiguration><Status>Enabled</Status></VersioningConfiguration>";
const REPLICATION_ONE: &str = "<ReplicationConfiguration><Role>arn:aws:iam::123456789012:role/x</Role><Rule><ID>r</ID><Status>Enabled</Status><Priority>1</Priority><DeleteMarkerReplication><Status>Enabled</Status></DeleteMarkerReplication><Filter><Prefix></Prefix></Filter><Destination><Bucket>arn:aws:s3:::remote</Bucket></Destination></Rule></ReplicationConfiguration>";
const REPLICATION_NO_RULE: &str = "<ReplicationConfiguration><Role>x</Role></ReplicationConfiguration>";
const POLICY_NO_VERSION: &str = r#"{"Statement":[{"Effect":"Allow","Principal":"*","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::BUCKET/*"]}]}"#;
const POLICY_ELSEWHERE: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":"*","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::elsewhere/*"]}]}"#;
const POLICY_OK: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":"*","Action":["s3:GetObject","s3:ListBucket"],"Resource":["arn:aws:s3:::BUCKET/*","arn:aws:s3:::BUCKET"]}]}"#;

async fn bucket(gw: &Gateway, stem: &str) -> String {
    let name = gw.bucket_name(stem);
    let made = Req::put(&name).send(gw).await;
    assert_eq!(made.status, StatusCode::OK, "{}", made.shown());
    name
}

async fn locked_bucket(gw: &Gateway, stem: &str) -> String {
    let name = gw.bucket_name(stem);
    let made = Req::put(&name).header("x-amz-bucket-object-lock-enabled", "true").send(gw).await;
    assert_eq!(made.status, StatusCode::OK, "{}", made.shown());
    name
}

/// What the requests of a test answered against what was expected: all of them are run, then the mismatches are reported.
#[derive(Default)]
struct Checks(parking_lot::Mutex<Vec<String>>);

impl Checks {
    /// The request is refused with the error `code` (any error when it is empty).
    async fn refused(&self, gw: &Gateway, request: Req, code: &str, line: u32) {
        let reply = request.send(gw).await;
        if reply.status.is_success() {
            self.0.lock().push(format!("line {line}: accepted, {}", reply.shown()));
        } else if !code.is_empty() && reply.error_code() != code {
            self.0.lock().push(format!("line {line}: answered another error, {}", reply.shown()));
        }
    }

    async fn accepted(&self, gw: &Gateway, request: Req, line: u32) {
        let reply = request.send(gw).await;
        if !reply.status.is_success() {
            self.0.lock().push(format!("line {line}: refused, {}", reply.shown()));
        }
    }

    fn done(&self) {
        let found = self.0.lock();
        assert!(found.is_empty(), "{}", found.join("
"));
    }
}

#[test]
fn documents_the_configurations_refuse_are_refused_with_their_own_error() {
    run(async {
        let gw = gateway().await;
        let t = Checks::default();
        let name = bucket(gw, "bad-documents").await;
        // cors: a document that is missing, empty, too large, without a rule, with a method that does not exist
        t.refused(gw, Req::put(&name).query("cors", "").with_md5(), "", line!()).await;
        t.refused(gw, Req::put(&name).query("cors", "").body(CORS_NO_RULE).with_md5(), "", line!()).await;
        t.refused(gw, Req::put(&name).query("cors", "").body(CORS_BAD_METHOD).with_md5(), "", line!()).await;
        t.refused(gw, Req::put(&name).query("cors", "").body(format!("<CORSConfiguration>{}</CORSConfiguration>", "<CORSRule><AllowedOrigin>*</AllowedOrigin><AllowedMethod>GET</AllowedMethod></CORSRule>".repeat(700))).with_md5(), "", line!()).await;
        t.refused(gw, Req::put(&name).query("cors", "").body(CORS_TWO_ORIGINS), "", line!()).await;
        t.accepted(gw, Req::put(&name).query("cors", "").body(CORS_TWO_ORIGINS).with_md5(), line!()).await;
        t.accepted(gw, Req::get(&name).query("cors", ""), line!()).await;
        // lifecycle
        t.refused(gw, Req::put(&name).query("lifecycle", ""), "", line!()).await;
        t.refused(gw, Req::put(&name).query("lifecycle", "").body(LIFECYCLE_BAD_DAYS).with_md5(), "", line!()).await;
        t.refused(gw, Req::put(&name).query("lifecycle", "").body(LIFECYCLE_NO_ACTION).with_md5(), "", line!()).await;
        t.refused(gw, Req::put(&name).query("lifecycle", "").body(LIFECYCLE_TIER).with_md5(), "", line!()).await;
        t.refused(gw, Req::put(&name).query("lifecycle", "").body("<LifecycleConfiguration>").with_md5(), "", line!()).await;
        t.accepted(gw, Req::put(&name).query("lifecycle", "").body(LIFECYCLE_ONE).with_md5(), line!()).await;
        t.accepted(gw, Req::put(&name).query("lifecycle", "").body(LIFECYCLE_ONE).with_md5(), line!()).await;
        t.accepted(gw, Req::put(&name).query("lifecycle", "").body(LIFECYCLE_RENAMED).with_md5(), line!()).await;
        t.accepted(gw, Req::put(&name).query("lifecycle", "").body(LIFECYCLE_ONE).with_md5(), line!()).await;
        t.accepted(gw, Req::put(&name).query("lifecycle", "").body(LIFECYCLE_WITHOUT_EXPIRY).with_md5(), line!()).await;
        t.accepted(gw, Req::get(&name).query("lifecycle", ""), line!()).await;
        // encryption
        t.refused(gw, Req::put(&name).query("encryption", ""), "", line!()).await;
        t.refused(gw, Req::put(&name).query("encryption", "").body(ENCRYPTION_BAD_ALGORITHM), "", line!()).await;
        t.refused(gw, Req::put(&name).query("encryption", "").body(ENCRYPTION_KEY_WITH_AES), "", line!()).await;
        t.refused(gw, Req::put(&name).query("encryption", "").body(ENCRYPTION_KMS_UNKNOWN), "", line!()).await;
        t.accepted(gw, Req::put(&name).query("encryption", "").body(ENCRYPTION_KMS_KNOWN), line!()).await;
        t.accepted(gw, Req::get(&name).query("encryption", ""), line!()).await;
        // notification
        t.refused(gw, Req::put(&name).query("notification", "").body(NOTIFICATION_BAD_ARN), "", line!()).await;
        t.refused(gw, Req::put(&name).query("notification", "").body(NOTIFICATION_BAD_EVENT), "", line!()).await;
        t.refused(gw, Req::put(&name).query("notification", "").body(NOTIFICATION_TOPIC), "", line!()).await;
        // tagging
        t.refused(gw, Req::put(&name).query("tagging", "").body(TAGS_DUPLICATE), "", line!()).await;
        t.refused(gw, Req::put(&name).query("tagging", "").body(TAGS_BAD_KEY), "", line!()).await;
        t.refused(gw, Req::put(&name).query("tagging", ""), "", line!()).await;
        // versioning
        t.refused(gw, Req::put(&name).query("versioning", "").body(VERSIONING_BAD), "", line!()).await;
        t.refused(gw, Req::put(&name).query("versioning", ""), "", line!()).await;
        t.accepted(gw, Req::put(&name).query("versioning", "").body(VERSIONING_MFA), line!()).await;
        t.accepted(gw, Req::put(&name).query("versioning", "").body(VERSIONING_EXCLUDED), line!()).await;
        t.accepted(gw, Req::get(&name).query("versioning", ""), line!()).await;
        t.accepted(gw, Req::put(&name).query("versioning", "").body(VERSIONING_SUSPENDED), line!()).await;
        t.accepted(gw, Req::put(&name).query("versioning", "").body(VERSIONING_ON), line!()).await;
        // replication: the destination cannot be reached, there are no rules
        t.refused(gw, Req::put(&name).query("replication", "").body(REPLICATION_ONE), "", line!()).await;
        t.refused(gw, Req::put(&name).query("replication", "").body(REPLICATION_NO_RULE), "", line!()).await;
        t.refused(gw, Req::put(&name).query("replication", ""), "", line!()).await;
        // object lock
        t.refused(gw, Req::put(&name).query("object-lock", "").body(LOCK_PLAIN).with_md5(), "", line!()).await;
        t.refused(gw, Req::put(&name).query("object-lock", "").with_md5(), "", line!()).await;
        // policy
        for document in [POLICY_NO_VERSION, POLICY_ELSEWHERE, "{", ""] {
            t.refused(gw, Req::put(&name).query("policy", "").body(document.replace("BUCKET", &name)), "", line!()).await;
        }
        t.refused(gw, Req::put(&name).query("policy", "").body(format!("{{\"Version\":\"2012-10-17\",\"Statement\":[{}]}}", "{\"Effect\":\"Allow\",\"Principal\":\"*\",\"Action\":[\"s3:GetObject\"],\"Resource\":[\"arn:aws:s3:::x/*\"]},".repeat(2000) + "{}")), "", line!()).await;
        t.accepted(gw, Req::put(&name).query("policy", "").body(POLICY_OK.replace("BUCKET", &name)), line!()).await;
        t.accepted(gw, Req::get(&name).query("policy", ""), line!()).await;
        t.accepted(gw, Req::get(&name).query("policyStatus", ""), line!()).await;
        t.done();
    });
}

#[test]
fn a_bucket_without_object_lock_cannot_take_a_lock_configuration_and_a_locked_one_takes_it() {
    run(async {
        let gw = gateway().await;
        let t = Checks::default();
        let plain = bucket(gw, "no-lock").await;
        t.refused(gw, Req::put(&plain).query("object-lock", "").body(LOCK_PLAIN).with_md5(), "InvalidBucketState", line!()).await;
        t.refused(gw, Req::get(&plain).query("object-lock", ""), "ObjectLockConfigurationNotFoundError", line!()).await;
        let locked = locked_bucket(gw, "lock-bucket").await;
        t.refused(gw, Req::put(&locked).query("object-lock", "").body(LOCK_BOTH).with_md5(), "", line!()).await;
        t.accepted(gw, Req::put(&locked).query("object-lock", "").body(LOCK_PLAIN).with_md5(), line!()).await;
        t.accepted(gw, Req::get(&locked).query("object-lock", ""), line!()).await;
        t.refused(gw, Req::put(&locked).query("versioning", "").body(VERSIONING_SUSPENDED), "", line!()).await;
        t.done();
    });
}

#[test]
fn configurations_that_were_never_set_are_not_found_with_their_own_error() {
    run(async {
        let gw = gateway().await;
        let t = Checks::default();
        let name = bucket(gw, "never-set").await;
        for (query, code) in [
            ("cors", "NoSuchCORSConfiguration"),
            ("lifecycle", "NoSuchLifecycleConfiguration"),
            ("encryption", "ServerSideEncryptionConfigurationNotFoundError"),
            ("policy", "NoSuchBucketPolicy"),
            ("tagging", "NoSuchTagSet"),
            ("replication", "ReplicationConfigurationNotFoundError"),
            ("object-lock", "ObjectLockConfigurationNotFoundError"),
        ] {
            t.refused(gw, Req::get(&name).query(query, ""), code, line!()).await;
        }
        t.accepted(gw, Req::get(&name).query("notification", ""), line!()).await;
        t.accepted(gw, Req::delete(&name).query("cors", ""), line!()).await;
        t.accepted(gw, Req::delete(&name).query("lifecycle", ""), line!()).await;
        t.accepted(gw, Req::delete(&name).query("encryption", ""), line!()).await;
        t.accepted(gw, Req::delete(&name).query("policy", ""), line!()).await;
        t.accepted(gw, Req::delete(&name).query("tagging", ""), line!()).await;
        t.refused(gw, Req::delete(&name).query("replication", ""), "", line!()).await;
        t.done();
    });
}

#[test]
fn the_object_lock_configuration_needs_a_body() {
    run(async {
        let gw = gateway().await;
        let t = Checks::default();
        let name = locked_bucket(gw, "lock-body").await;
        t.refused(gw, Req::put(&name).query("object-lock", ""), "", line!()).await;
        t.done();
    });
}
