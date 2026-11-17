//! Malformed or unusual server answers: every parser reports garbage as an error, optional parts may be missing.
use crate::common::*;
use crate::fake::{Fake, Resp};
use s3lite_s3client::{CopyPartArgs, ObjectRef, PresignTarget, UploadRef};
use s3lite_s3client::{credentials, GetObjectOptions, ListObjectsOptions, Options, PutObjectOptions, ToErrorResponse};
use tokio::io::AsyncReadExt;

fn garbage() -> Resp {
    Resp::ok().body(b"<<not xml")
}

#[tokio::test]
async fn xml_answers_that_do_not_parse_are_errors() {
    let fake = constant(garbage()).await;
    let c = client(&fake);
    let core = core(&fake);
    assert!(c.GetObjectLockConfig(&(), "bucket").await.is_err());
    assert!(c.GetObjectRetention(&(), "bucket", "o", "").await.is_err());
    assert!(c.GetObjectLegalHold(&(), "bucket", "o", "").await.is_err());
    assert!(core.CopyObject(&(), "src", "o", "dst", "o", Default::default(), Default::default(), PutObjectOptions::default()).await.is_err());
    assert!(core.CopyObjectPart(&(), CopyPartArgs { src: ObjectRef::new("src", "o"), dest: ObjectRef::new("dst", "o"), uploadID: "u", partID: 1, startOffset: 0, length: 1, metadata: Default::default() }).await.is_err());
    assert!(core.ListObjectParts(&(), UploadRef::new("bucket", "o", "u"), 0, 0).await.is_err());
    assert!(core.NewMultipartUpload(&(), "bucket", "o", PutObjectOptions::default()).await.is_err());
    assert!(core.CompleteMultipartUpload(&(), "bucket", "o", "u", vec![], PutObjectOptions::default()).await.is_err());
    assert!(c.GetBucketVersioning(&(), "bucket").await.is_err());
}

#[tokio::test]
async fn versioning_without_excluded_prefixes() {
    let fake = constant(Resp::xml(200, "<VersioningConfiguration><Status>Suspended</Status></VersioningConfiguration>")).await;
    let v = client(&fake).GetBucketVersioning(&(), "bucket").await.unwrap();
    assert!(v.Suspended() && !v.Enabled());
    assert!(v.ExcludedPrefixes.is_empty());
}

#[tokio::test]
async fn lifecycle_headers_are_read_piece_by_piece() {
    // expiry date without a closing quote, rule id only, and the restore header without a date
    for (expiration, rule, date_zero) in [("expiry-date=\"unterminated", "", true), ("rule-id=\"only-rule\"", "only-rule", true), ("rule-id=\"unterminated", "", true), ("expiry-date=\"garbage\", rule-id=\"r\"", "r", true)] {
        let fake = constant(Resp::ok().header("Content-Length", "1").header("x-amz-expiration", expiration).header("x-amz-restore", "ongoing-request=\"true\"")).await;
        let c = client(&fake);
        let i = c.StatObject(&(), "bucket", "o", GetObjectOptions::default()).await.unwrap();
        assert_eq!(i.ExpirationRuleID, rule, "{expiration}");
        assert_eq!(i.Expiration.is_zero(), date_zero);
        let r = i.Restore.unwrap();
        assert!(r.OngoingRestore && r.ExpiryTime.is_zero());
        // the same header on an upload response
        let up = client(&fake).PutObject(&(), "bucket", "o", rd(b"x".to_vec()), 1, PutObjectOptions::default()).await.unwrap();
        assert_eq!(up.ExpirationRuleID, rule, "{expiration}");
    }
    let restore = constant(Resp::ok().header("Content-Length", "1").header("x-amz-restore", "ongoing-request=\"false\", expiry-date=\"nope")).await;
    let i = client(&restore).StatObject(&(), "bucket", "o", GetObjectOptions::default()).await.unwrap();
    assert!(!i.Restore.unwrap().OngoingRestore);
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
        o.Region = String::new();
        o.MaxRetries = 5;
    });
    let e = c.GetBucketPolicy(&(), "bucket").await.unwrap_err();
    assert_eq!(ToErrorResponse(&e).Code, "AuthorizationHeaderMalformed");
    // lookup, first attempt, the corrected attempt that fails again: then the error is final
    assert_eq!(fake.count(), 3);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sts_responses_may_carry_other_elements_before_the_credentials() {
    let body = "<AssumeRoleResponse><ResponseMetadata><RequestId>r</RequestId></ResponseMetadata><AssumeRoleResult><AssumedRoleUser><Arn>x</Arn></AssumedRoleUser><Credentials><AccessKeyId>A</AccessKeyId><SecretAccessKey>S</SecretAccessKey><SessionToken>T</SessionToken><Expiration>not a date</Expiration></Credentials></AssumeRoleResult></AssumeRoleResponse>";
    let fake = Fake::start(move |_| Resp::xml(200, body)).await;
    let c = credentials::NewSTSAssumeRole(&format!("http://{}", fake.host()), credentials::STSAssumeRoleOptions { AccessKey: "AK".into(), SecretKey: "SK".into(), ..Default::default() }).unwrap();
    let v = c.Get().unwrap();
    assert_eq!((v.AccessKeyID.as_str(), v.SessionToken.as_str()), ("A", "T"));
    assert!(!c.IsExpired(), "an unreadable expiry date falls back to one hour");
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
    let v = credentials::NewIAM(&format!("http://{}", fake.host())).Get().unwrap();
    assert_eq!(v.AccessKeyID, "A");
}

#[tokio::test]
async fn an_elb_style_amazon_host_has_no_region_to_derive() {
    // the host looks like an amazon endpoint but carries no region: signing falls back to the default region
    let c = s3lite_s3client::New("s3.lb.elb.amazonaws.com", Options::<()> { Creds: credentials::NewStaticV4(AK, SK, ""), Secure: true, MaxRetries: 1, ..Default::default() }).unwrap();
    let u = c.PresignedGetObject(&(), PresignTarget { bucketName: "bucket", objectName: "o", expires: std::time::Duration::from_secs(5) }, &s3lite_urlkit::Values::default()).unwrap();
    assert!(u.RawQuery.contains("us-east-1%2Fs3%2Faws4_request"), "{}", u.RawQuery);
    // the lookup path gives up quickly when the host does not resolve
    let e = c.BucketExists(&(), "bucket").await.unwrap_err();
    let _ = e;
}

#[tokio::test]
async fn listing_errors_can_be_cloned_with_the_item() {
    let fake = constant(Resp::error(403, "AccessDenied", "denied")).await;
    let mut rx = client(&fake).ListObjects(&(), "bucket", ListObjectsOptions::default());
    let item = rx.recv().await.unwrap();
    let copy = item.clone();
    assert_eq!(copy.Err.as_ref().unwrap().to_string(), item.Err.as_ref().unwrap().to_string());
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
    let mut obj = c.GetObject(&(), "bucket", "o", GetObjectOptions::default()).await.unwrap();
    let mut first = [0u8; 4];
    assert_eq!(obj.Read(&mut first).await.unwrap(), 4);
    // the size is not known from the GET: Stat asks the server
    let before = fake.count();
    assert_eq!(obj.Stat().await.unwrap().Size, 10);
    assert_eq!(fake.last().method, "HEAD");
    assert_eq!(fake.count(), before + 1);
    // with the size known a seek from the end needs no request
    let n = fake.count();
    assert_eq!(obj.Seek(-2, 2).await.unwrap(), 8);
    assert_eq!(fake.count(), n);
    let mut rest = Vec::new();
    obj.read_to_end(&mut rest).await.unwrap();
    assert_eq!(rest, b"89");
}
