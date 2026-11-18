//! Malformed or unusual server answers: every parser reports garbage as an error, optional parts may be missing.
use s3lite_s3client::{ObjectUpload, CopyObjectOptions};
use crate::common::*;
use crate::fake::{Fake, Resp};
use s3lite_s3client::{CopyPartArgs, ObjectRef, UploadRef};
use s3lite_s3client::{credentials, GetObjectOptions, ListObjectsOptions, PutObjectOptions, to_error_response};
use tokio::io::AsyncReadExt;

fn garbage() -> Resp {
    Resp::ok().body(b"<<not xml")
}

#[tokio::test]
async fn xml_answers_that_do_not_parse_are_errors() {
    let fake = constant(garbage()).await;
    let c = client(&fake);
    let core = core(&fake);
    assert!(c.get_object_lock_config(&(), "bucket").await.is_err());
    assert!(c.get_object_retention(&(), "bucket", "o", "").await.is_err());
    assert!(c.get_object_legal_hold(&(), "bucket", "o", "").await.is_err());
    assert!(core.copy_object(&(), ObjectRef::new("src", "o"), ObjectRef::new("dst", "o"), CopyObjectOptions { metadata: Default::default(), source: Default::default(), destination: PutObjectOptions::default() }).await.is_err());
    assert!(core.copy_object_part(&(), CopyPartArgs { src: ObjectRef::new("src", "o"), dest: ObjectRef::new("dst", "o"), upload_id: "u", part_id: 1, start_offset: 0, length: 1, metadata: Default::default() }).await.is_err());
    assert!(core.list_object_parts(&(), UploadRef::new("bucket", "o", "u"), 0, 0).await.is_err());
    assert!(core.new_multipart_upload(&(), "bucket", "o", PutObjectOptions::default()).await.is_err());
    assert!(core.complete_multipart_upload(&(), UploadRef::new("bucket", "o", "u"), vec![], PutObjectOptions::default()).await.is_err());
    assert!(c.get_bucket_versioning(&(), "bucket").await.is_err());
}

#[tokio::test]
async fn versioning_without_excluded_prefixes() {
    let fake = constant(Resp::xml(200, "<VersioningConfiguration><Status>Suspended</Status></VersioningConfiguration>")).await;
    let v = client(&fake).get_bucket_versioning(&(), "bucket").await.unwrap();
    assert!(v.suspended() && !v.enabled());
    assert!(v.excluded_prefixes.is_empty());
}

#[tokio::test]
async fn lifecycle_headers_are_read_piece_by_piece() {
    // expiry date without a closing quote, rule id only, and the restore header without a date
    for (expiration, rule, date_zero) in [("expiry-date=\"unterminated", "", true), ("rule-id=\"only-rule\"", "only-rule", true), ("rule-id=\"unterminated", "", true), ("expiry-date=\"garbage\", rule-id=\"r\"", "r", true)] {
        let fake = constant(Resp::ok().header("Content-Length", "1").header("x-amz-expiration", expiration).header("x-amz-restore", "ongoing-request=\"true\"")).await;
        let c = client(&fake);
        let i = c.stat_object(&(), "bucket", "o", GetObjectOptions::default()).await.unwrap();
        assert_eq!(i.expiration_rule_id, rule, "{expiration}");
        assert_eq!(i.expiration.is_zero(), date_zero);
        let r = i.restore.unwrap();
        assert!(r.ongoing_restore && r.expiry_time.is_zero());
        // the same header on an upload response
        let up = client(&fake).put_object(&(), ObjectUpload::new("bucket", "o", rd(b"x".to_vec()), 1), PutObjectOptions::default()).await.unwrap();
        assert_eq!(up.expiration_rule_id, rule, "{expiration}");
    }
    let restore = constant(Resp::ok().header("Content-Length", "1").header("x-amz-restore", "ongoing-request=\"false\", expiry-date=\"nope")).await;
    let i = client(&restore).stat_object(&(), "bucket", "o", GetObjectOptions::default()).await.unwrap();
    assert!(!i.restore.unwrap().ongoing_restore);
}

#[tokio::test]
async fn a_region_that_keeps_being_reported_is_not_retried_forever() {
    let fake = Fake::start(|r| {
        if r.has_query("location") {
            Resp::xml(200, "<LocationConstraint>us-east-1</LocationConstraint>")
        } else {
            Resp::xml(400, "<Error><Code>AuthorizationHeaderMalformed</Code><Message>wrong region</Message><Region>eu-west-1</Region></Error>")
        }
    })
    .await;
    let c = client_with(&fake, |o| {
        o.region = String::new();
        o.max_retries = 5;
    });
    let e = c.get_bucket_policy(&(), "bucket").await.unwrap_err();
    assert_eq!(to_error_response(&e).code, "AuthorizationHeaderMalformed");
    // lookup, first attempt, the corrected attempt that fails again: then the error is final
    assert_eq!(fake.count(), 3);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sts_responses_may_carry_other_elements_before_the_credentials() {
    let body = "<AssumeRoleResponse><ResponseMetadata><RequestId>r</RequestId></ResponseMetadata><AssumeRoleResult><AssumedRoleUser><Arn>x</Arn></AssumedRoleUser><Credentials><AccessKeyId>A</AccessKeyId><SecretAccessKey>S</SecretAccessKey><SessionToken>T</SessionToken><Expiration>not a date</Expiration></Credentials></AssumeRoleResult></AssumeRoleResponse>";
    let fake = Fake::start(move |_| Resp::xml(200, body)).await;
    let c = credentials::new_sts_assume_role(&format!("http://{}", fake.host()), credentials::STSAssumeRoleOptions { access_key: "AK".into(), secret_key: "SK".into(), ..Default::default() }).unwrap();
    let v = c.get_value().unwrap();
    assert_eq!((v.access_key_id.as_str(), v.session_token.as_str()), ("A", "T"));
    assert!(!c.is_expired(), "an unreadable expiry date falls back to one hour");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn iam_without_imds_token_support_still_reads_the_role() {
    // the token endpoint hangs up (transport error), the v1 requests work
    let fake = Fake::start(|r| match r.path.as_str() {
        "/latest/api/token" => Resp::hang_up(),
        "/latest/meta-data/iam/security-credentials/" => Resp::ok().body(b"role"),
        _ => Resp::ok().body(br#"{"AccessKeyId":"A","SecretAccessKey":"S","Token":"T","Expiration":"2099-01-01T00:00:00Z"}"#),
    })
    .await;
    let v = credentials::new_iam(&format!("http://{}", fake.host())).get_value().unwrap();
    assert_eq!(v.access_key_id, "A");
}

#[tokio::test]
async fn listing_errors_can_be_cloned_with_the_item() {
    let fake = constant(Resp::error(403, "AccessDenied", "denied")).await;
    let mut receiver = client(&fake).list_objects(&(), "bucket", ListObjectsOptions::default());
    let item = receiver.recv().await.unwrap();
    let copy = item.clone();
    assert_eq!(copy.err.as_ref().unwrap().to_string(), item.err.as_ref().unwrap().to_string());
}

#[tokio::test]
async fn objects_of_unknown_length_are_statted_before_seeking_from_the_end() {
    // a GET answer without Content-Length (the body ends with the connection) that honours open ended ranges
    let body = b"0123456789".to_vec();
    let fake = Fake::start(move |r| {
        if r.method == "HEAD" {
            return Resp::ok().header("Content-Length", "10");
        }
        match r.header("range") {
            Some("bytes=8-") => Resp { no_length: true, ..Resp::new(206).header("Content-Range", "bytes 8-9/10").body(&body[8..]) },
            _ => Resp { no_length: true, ..Resp::ok().body(&body) },
        }
    })
    .await;
    let c = client(&fake);
    let mut object = c.get_object(&(), "bucket", "o", GetObjectOptions::default()).await.unwrap();
    let mut first = [0u8; 4];
    assert_eq!(object.read_into(&mut first).await.unwrap(), 4);
    // the size is not known from the GET: Stat asks the server
    let before = fake.count();
    assert_eq!(object.fetch_stat().await.unwrap().size, 10);
    assert_eq!(fake.last().method, "HEAD");
    assert_eq!(fake.count(), before + 1);
    // with the size known a seek from the end needs no request
    let n = fake.count();
    assert_eq!(object.seek(-2, 2).await.unwrap(), 8);
    assert_eq!(fake.count(), n);
    let mut rest = Vec::new();
    object.read_to_end(&mut rest).await.unwrap();
    assert_eq!(rest, b"89");
}
