//! Bucket level calls against the scripted endpoint.
use crate::common::*;
use crate::fake::{Fake, Resp};
use s3lite_s3client::{credentials, MakeBucketOptions, to_error_response};

#[tokio::test]
async fn make_bucket_in_the_default_region_has_no_body() {
    let fake = constant(Resp::ok()).await;
    let c = client(&fake);
    c.make_bucket(&(), "my-bucket", MakeBucketOptions::default()).await.unwrap();
    let r = fake.last();
    assert_eq!((r.method.as_str(), r.path.as_str()), ("PUT", "/my-bucket/"));
    assert!(r.body.is_empty());
    assert!(r.header("x-amz-bucket-object-lock-enabled").is_none());
    assert!(r.header("authorization").unwrap().starts_with("AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/"));
    assert_eq!(r.header("x-amz-content-sha256"), Some(s3lite_s3client::signer::EMPTY_SHA256));
}

#[tokio::test]
async fn make_bucket_in_another_region_sends_the_location_constraint() {
    let fake = constant(Resp::ok()).await;
    let c = client(&fake);
    c.make_bucket(&(), "my-bucket", MakeBucketOptions { region: "eu-west-1".into(), object_locking: true, force_create: true, ..Default::default() }).await.unwrap();
    let r = fake.last();
    assert!(r.body_str().contains("<LocationConstraint>eu-west-1</LocationConstraint>"), "{}", r.body_str());
    assert_eq!(r.header("x-amz-bucket-object-lock-enabled"), Some("true"));
    assert_eq!(r.header("x-minio-force-create"), Some("true"));
    assert!(r.header("authorization").unwrap().contains("/eu-west-1/s3/"));
    // a region on the client is used when the options carry none
    let c = client_with(&fake, |o| o.region = "ap-south-1".into());
    c.make_bucket(&(), "my-bucket", MakeBucketOptions::default()).await.unwrap();
    assert!(fake.last().body_str().contains("ap-south-1"));
    // the region of the new bucket is remembered: the next request signs for it
    c.bucket_exists(&(), "my-bucket").await.unwrap();
}

#[tokio::test]
async fn make_bucket_validates_the_name_strictly_and_surfaces_server_errors() {
    let fake = Fake::start(|_| Resp::error(409, "BucketAlreadyOwnedByYou", "exists")).await;
    let c = client(&fake);
    let e = c.make_bucket(&(), "Not_Valid", MakeBucketOptions::default()).await.unwrap_err();
    assert_eq!(e.to_string(), "Bucket name contains invalid characters");
    assert_eq!(fake.count(), 0);
    let e = c.make_bucket(&(), "valid-name", MakeBucketOptions::default()).await.unwrap_err();
    let er = to_error_response(&e);
    assert_eq!((er.code.as_str(), er.status_code, er.request_id.as_str(), er.host_id.as_str()), ("BucketAlreadyOwnedByYou", 409, "REQ1", "HOST1"));
}

#[tokio::test]
async fn bucket_exists_maps_not_found_to_false() {
    let fake = Fake::start(|r| match r.path.as_str() {
        "/found/" => Resp::ok(),
        "/gone/" => Resp::new(404),
        _ => Resp::error(403, "AccessDenied", "denied"),
    })
    .await;
    let c = client(&fake);
    assert!(c.bucket_exists(&(), "found").await.unwrap());
    assert!(!c.bucket_exists(&(), "gone").await.unwrap());
    assert_eq!(to_error_response(&c.bucket_exists(&(), "other").await.unwrap_err()).code, "AccessDenied");
    assert!(c.bucket_exists(&(), "x").await.is_err());
    assert_eq!(fake.requests()[0].method, "HEAD");
}

#[tokio::test]
async fn anonymous_and_v2_clients_sign_accordingly() {
    let fake = constant(Resp::ok()).await;
    let anon = client_with(&fake, |o| o.creds = credentials::new_static_v4("", "", ""));
    anon.bucket_exists(&(), "bucket").await.unwrap();
    assert!(fake.last().header("authorization").is_none());
    let v2 = client_with(&fake, |o| o.creds = credentials::new_static_v2(AK, SK, "session"));
    v2.bucket_exists(&(), "bucket").await.unwrap();
    let r = fake.last();
    assert!(r.header("authorization").unwrap().starts_with("AWS AKIAIOSFODNN7EXAMPLE:"), "{:?}", r.header("authorization"));
    assert_eq!(r.header("x-amz-security-token"), Some("session"));
    assert!(r.header("date").is_some() || r.header("x-amz-date").is_some());
    // session tokens are signed on V4 as well
    let v4 = client_with(&fake, |o| o.creds = credentials::new_static_v4(AK, SK, "session"));
    v4.bucket_exists(&(), "bucket").await.unwrap();
    assert_eq!(fake.last().header("x-amz-security-token"), Some("session"));
    // credentials that cannot be retrieved fail the call before any network traffic
    let n = fake.count();
    struct Broken;
    impl credentials::Provider for Broken {
        fn retrieve(&self) -> anyhow::Result<credentials::Value> {
            Err(anyhow::anyhow!("no credentials"))
        }
        fn is_expired(&self) -> bool {
            true
        }
    }
    let bad = client_with(&fake, |o| o.creds = credentials::new(Box::new(Broken)));
    assert_eq!(bad.bucket_exists(&(), "bucket").await.unwrap_err().to_string(), "no credentials");
    assert_eq!(fake.count(), n);
}
