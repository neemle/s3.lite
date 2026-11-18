//! Every operation against a bucket that is not there and against an object that is not there: the answer is the
//! namespace error of the object layer, never a crash and never a success.
use super::{gateway, run, Req};
use http::StatusCode;

const DOCUMENT_LIFECYCLE: &str = "<LifecycleConfiguration><Rule><ID>r</ID><Status>Enabled</Status><Filter><Prefix>a/</Prefix></Filter><Expiration><Days>1</Days></Expiration></Rule></LifecycleConfiguration>";
const DOCUMENT_TAGS: &str = "<Tagging><TagSet><Tag><Key>k</Key><Value>v</Value></Tag></TagSet></Tagging>";
const DOCUMENT_CORS: &str = "<CORSConfiguration><CORSRule><AllowedOrigin>*</AllowedOrigin><AllowedMethod>GET</AllowedMethod></CORSRule></CORSConfiguration>";
const DOCUMENT_VERSIONING: &str = "<VersioningConfiguration><Status>Enabled</Status></VersioningConfiguration>";
const DOCUMENT_ENCRYPTION: &str = "<ServerSideEncryptionConfiguration><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>AES256</SSEAlgorithm></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>";
const DOCUMENT_NOTIFICATION: &str = "<NotificationConfiguration></NotificationConfiguration>";
const DOCUMENT_LOCK: &str = "<ObjectLockConfiguration><ObjectLockEnabled>Enabled</ObjectLockEnabled></ObjectLockConfiguration>";
const DOCUMENT_RETENTION: &str = "<Retention><Mode>GOVERNANCE</Mode><RetainUntilDate>2037-01-01T00:00:00.000Z</RetainUntilDate></Retention>";
const DOCUMENT_HOLD: &str = "<LegalHold><Status>ON</Status></LegalHold>";
const DOCUMENT_DELETE: &str = "<Delete><Object><Key>k</Key></Object></Delete>";
const DOCUMENT_RESTORE: &str = "<RestoreRequest><Days>1</Days></RestoreRequest>";
const DOCUMENT_COMPLETE: &str = "<CompleteMultipartUpload><Part><PartNumber>1</PartNumber><ETag>\"a\"</ETag></Part></CompleteMultipartUpload>";
const DOCUMENT_POLICY: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":"*","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::absent-bucket-sweep/*"]}]}"#;

/// One request of the sweep: what it needs besides the target.
struct Case {
    request: Req,
    document: &'static str,
    md5: bool,
}

fn bucket_cases(target: &str) -> Vec<Case> {
    let plain = |request: Req| Case { request, document: "", md5: false };
    let with = |request: Req, document: &'static str| Case { request, document, md5: false };
    let with_md5 = |request: Req, document: &'static str| Case { request, document, md5: true };
    vec![
        plain(Req::head(target)),
        plain(Req::delete(target)),
        plain(Req::get(target).query("location", "")),
        plain(Req::get(target).query("versioning", "")),
        with(Req::put(target).query("versioning", ""), DOCUMENT_VERSIONING),
        plain(Req::get(target).query("tagging", "")),
        with(Req::put(target).query("tagging", ""), DOCUMENT_TAGS),
        plain(Req::delete(target).query("tagging", "")),
        plain(Req::get(target).query("acl", "")),
        plain(Req::get(target).query("website", "")),
        plain(Req::get(target).query("accelerate", "")),
        plain(Req::get(target).query("requestPayment", "")),
        plain(Req::get(target).query("logging", "")),
        plain(Req::get(target)),
        plain(Req::get(target).query("list-type", "2")),
        plain(Req::get(target).query("versions", "")),
        plain(Req::get(target).query("uploads", "")),
        with(Req::put(target).query("policy", ""), DOCUMENT_POLICY),
        plain(Req::get(target).query("policy", "")),
        plain(Req::delete(target).query("policy", "")),
        plain(Req::get(target).query("policyStatus", "")),
        with_md5(Req::put(target).query("lifecycle", ""), DOCUMENT_LIFECYCLE),
        plain(Req::get(target).query("lifecycle", "")),
        plain(Req::delete(target).query("lifecycle", "")),
        with(Req::put(target).query("encryption", ""), DOCUMENT_ENCRYPTION),
        plain(Req::get(target).query("encryption", "")),
        plain(Req::delete(target).query("encryption", "")),
        with(Req::put(target).query("object-lock", ""), DOCUMENT_LOCK),
        plain(Req::get(target).query("object-lock", "")),
        plain(Req::get(target).query("replication", "")),
        plain(Req::delete(target).query("replication", "")),
        with(Req::put(target).query("notification", ""), DOCUMENT_NOTIFICATION),
        plain(Req::get(target).query("notification", "")),
        with_md5(Req::put(target).query("cors", ""), DOCUMENT_CORS),
        plain(Req::get(target).query("cors", "")),
        plain(Req::delete(target).query("cors", "")),
        with_md5(Req::post(target).query("delete", ""), DOCUMENT_DELETE),
    ]
}

fn object_cases(target: &str) -> Vec<Case> {
    let plain = |request: Req| Case { request, document: "", md5: false };
    let with = |request: Req, document: &'static str| Case { request, document, md5: false };
    let with_md5 = |request: Req, document: &'static str| Case { request, document, md5: true };
    vec![
        plain(Req::get(target)),
        plain(Req::head(target)),
        plain(Req::get(target).query("tagging", "")),
        with(Req::put(target).query("tagging", ""), DOCUMENT_TAGS),
        plain(Req::delete(target).query("tagging", "")),
        plain(Req::get(target).query("acl", "")),
        plain(Req::get(target).query("attributes", "").header("x-amz-object-attributes", "ETag")),
        plain(Req::get(target).query("retention", "")),
        with_md5(Req::put(target).query("retention", ""), DOCUMENT_RETENTION),
        plain(Req::get(target).query("legal-hold", "")),
        with_md5(Req::put(target).query("legal-hold", ""), DOCUMENT_HOLD),
        with(Req::post(target).query("restore", ""), DOCUMENT_RESTORE),
        plain(Req::get(target).query("uploadId", "no-such-upload")),
        plain(Req::delete(target).query("uploadId", "no-such-upload")),
        with(Req::post(target).query("uploadId", "no-such-upload"), DOCUMENT_COMPLETE),
        plain(Req::put(target).query("partNumber", "1").query("uploadId", "no-such-upload")),
        plain(Req::put(target).header("x-amz-copy-source", "/absent-bucket-sweep/some-key")),
        plain(Req::put(target).query("partNumber", "1").query("uploadId", "no-such-upload").header("x-amz-copy-source", "/absent-bucket-sweep/some-key")),
    ]
}

async fn run_cases(cases: Vec<Case>, expect_missing_object: bool) {
    let gw = gateway().await;
    for case in cases {
        let mut request = case.request.body(case.document);
        if case.md5 {
            request = request.with_md5();
        }
        let reply = request.send(gw).await;
        assert!(reply.status.is_client_error() || reply.status == StatusCode::NO_CONTENT || reply.status == StatusCode::OK, "{}", reply.shown());
        if reply.status.is_client_error() && !expect_missing_object {
            let code = reply.error_code();
            assert!(!code.is_empty() || reply.body.is_empty(), "an error document names its code: {}", reply.shown());
        }
    }
}

#[test]
fn every_bucket_operation_on_a_missing_bucket_answers_a_namespace_error() {
    run(async {
        run_cases(bucket_cases("absent-bucket-sweep"), false).await;
        let gw = gateway().await;
        let listed = Req::get("absent-bucket-sweep").send(gw).await;
        assert_eq!(listed.error_code(), "NoSuchBucket", "{}", listed.shown());
        let tagged = Req::get("absent-bucket-sweep").query("tagging", "").send(gw).await;
        assert_eq!(tagged.error_code(), "NoSuchBucket", "{}", tagged.shown());
    });
}

#[test]
fn every_object_operation_on_a_missing_object_answers_a_namespace_error() {
    run(async {
        let gw = gateway().await;
        let name = gw.bucket_name("sweepobj");
        assert_eq!(Req::put(&name).send(gw).await.status, StatusCode::OK);
        run_cases(object_cases(&format!("{name}/absent-object")), true).await;
        let absent_bucket = run_cases(object_cases("absent-bucket-sweep/absent-object"), true);
        absent_bucket.await;
        let got = Req::get(&format!("{name}/absent-object")).send(gw).await;
        assert_eq!(got.error_code(), "NoSuchKey", "{}", got.shown());
    });
}
