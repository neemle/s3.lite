//! Bucket level calls against the scripted endpoint.
use crate::common::*;
use crate::fake::{Fake, Resp};
use s3lite_s3client::{DefaultRetention};
use s3lite_s3client::{credentials, tags, MakeBucketOptions, RetentionMode, ToErrorResponse};

#[tokio::test]
async fn make_bucket_in_the_default_region_has_no_body() {
    let fake = constant(Resp::ok()).await;
    let c = client(&fake);
    c.MakeBucket(&(), "my-bucket", MakeBucketOptions::default()).await.unwrap();
    let r = fake.last();
    assert_eq!((r.method.as_str(), r.path.as_str()), ("PUT", "/my-bucket/"));
    assert!(r.body.is_empty());
    assert!(r.header("x-amz-bucket-object-lock-enabled").is_none());
    assert!(r.header("authorization").unwrap().starts_with("AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/"));
    assert_eq!(r.header("x-amz-content-sha256"), Some(s3lite_s3client::signer::emptySHA256));
}

#[tokio::test]
async fn make_bucket_in_another_region_sends_the_location_constraint() {
    let fake = constant(Resp::ok()).await;
    let c = client(&fake);
    c.MakeBucket(&(), "my-bucket", MakeBucketOptions { Region: "eu-west-1".into(), ObjectLocking: true, ForceCreate: true, ..Default::default() }).await.unwrap();
    let r = fake.last();
    assert!(r.body_str().contains("<LocationConstraint>eu-west-1</LocationConstraint>"), "{}", r.body_str());
    assert_eq!(r.header("x-amz-bucket-object-lock-enabled"), Some("true"));
    assert_eq!(r.header("x-minio-force-create"), Some("true"));
    assert!(r.header("authorization").unwrap().contains("/eu-west-1/s3/"));
    // a region on the client is used when the options carry none
    let c = client_with(&fake, |o| o.Region = "ap-south-1".into());
    c.MakeBucket(&(), "my-bucket", MakeBucketOptions::default()).await.unwrap();
    assert!(fake.last().body_str().contains("ap-south-1"));
    // the region of the new bucket is remembered: the next request signs for it
    c.BucketExists(&(), "my-bucket").await.unwrap();
}

#[tokio::test]
async fn make_bucket_validates_the_name_strictly_and_surfaces_server_errors() {
    let fake = Fake::start(|_| Resp::error(409, "BucketAlreadyOwnedByYou", "exists")).await;
    let c = client(&fake);
    let e = c.MakeBucket(&(), "Not_Valid", MakeBucketOptions::default()).await.unwrap_err();
    assert_eq!(e.to_string(), "Bucket name contains invalid characters");
    assert_eq!(fake.count(), 0);
    let e = c.MakeBucket(&(), "valid-name", MakeBucketOptions::default()).await.unwrap_err();
    let er = ToErrorResponse(&e);
    assert_eq!((er.Code.as_str(), er.StatusCode, er.RequestID.as_str(), er.HostID.as_str()), ("BucketAlreadyOwnedByYou", 409, "REQ1", "HOST1"));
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
    assert!(c.BucketExists(&(), "found").await.unwrap());
    assert!(!c.BucketExists(&(), "gone").await.unwrap());
    assert_eq!(ToErrorResponse(&c.BucketExists(&(), "other").await.unwrap_err()).Code, "AccessDenied");
    assert!(c.BucketExists(&(), "x").await.is_err());
    assert_eq!(fake.requests()[0].method, "HEAD");
}

#[tokio::test]
async fn remove_bucket_and_list_buckets() {
    let listing = "<ListAllMyBucketsResult><Owner><ID>o</ID></Owner><Buckets><Bucket><Name>a</Name><CreationDate>2024-01-02T03:04:05.000Z</CreationDate></Bucket><Bucket><Name>b</Name><CreationDate>garbage</CreationDate></Bucket></Buckets></ListAllMyBucketsResult>";
    let fake = Fake::start(move |r| match r.method.as_str() {
        "GET" => Resp::xml(200, listing),
        _ => Resp::new(204),
    })
    .await;
    let c = client(&fake);
    c.RemoveBucket(&(), "my-bucket").await.unwrap();
    assert_eq!((fake.last().method.as_str(), fake.last().path.as_str()), ("DELETE", "/my-bucket/"));
    assert!(c.RemoveBucket(&(), "x").await.is_err());
    let list = c.ListBuckets(&()).await.unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].Name, "a");
    assert_eq!(list[0].CreationDate.timestamp(), 1704164645);
    assert_eq!(list[1].Name, "b");
    assert!(list[1].CreationDate.is_zero(), "an unparsable date reads as the zero time");
    assert_eq!(fake.last().path, "/");
    // an empty or non xml answer
    let none = constant(Resp::xml(200, "<ListAllMyBucketsResult/>")).await;
    assert!(client(&none).ListBuckets(&()).await.unwrap().is_empty());
    let bad = constant(Resp::ok().body(b"<<")).await;
    assert!(client(&bad).ListBuckets(&()).await.is_err());
}

#[tokio::test]
async fn versioning_get_and_set() {
    let fake = Fake::start(|r| {
        if r.method == "GET" {
            Resp::xml(200, "<VersioningConfiguration><Status>Enabled</Status><MfaDelete>Disabled</MfaDelete><ExcludeFolders>true</ExcludeFolders><ExcludedPrefixes><Prefix>a/</Prefix><Prefix>b/</Prefix></ExcludedPrefixes></VersioningConfiguration>")
        } else {
            Resp::ok()
        }
    })
    .await;
    let c = client(&fake);
    let v = c.GetBucketVersioning(&(), "bucket").await.unwrap();
    assert_eq!((v.Status.as_str(), v.MFADelete.as_str(), v.ExcludeFolders), ("Enabled", "Disabled", true));
    assert_eq!(v.ExcludedPrefixes, vec!["a/".to_string(), "b/".to_string()]);
    assert_eq!(fake.last().q("versioning"), Some(""));
    c.EnableVersioning(&(), "bucket").await.unwrap();
    let r = fake.last();
    assert_eq!(r.method, "PUT");
    assert!(r.body_str().contains("<Status>Enabled</Status>"));
    assert!(r.header("content-md5").is_some());
    c.SuspendVersioning(&(), "bucket").await.unwrap();
    assert!(fake.last().body_str().contains("<Status>Suspended</Status>"));
    // an empty body is an unconfigured bucket
    let empty = constant(Resp::ok()).await;
    assert_eq!(client(&empty).GetBucketVersioning(&(), "bucket").await.unwrap().Status, "");
    assert!(c.GetBucketVersioning(&(), "x").await.is_err());
    assert!(c.EnableVersioning(&(), "x").await.is_err());
    assert!(client(&constant(Resp::ok().body(b"<<")).await).GetBucketVersioning(&(), "bucket").await.is_err());
}

#[tokio::test]
async fn object_lock_configuration() {
    let fake = Fake::start(|r| {
        if r.method == "GET" {
            Resp::xml(200, "<ObjectLockConfiguration><ObjectLockEnabled>Enabled</ObjectLockEnabled><Rule><DefaultRetention><Mode>GOVERNANCE</Mode><Years>2</Years></DefaultRetention></Rule></ObjectLockConfiguration>")
        } else {
            Resp::ok()
        }
    })
    .await;
    let c = client(&fake);
    let (lock, mode, validity, unit) = c.GetObjectLockConfig(&(), "bucket").await.unwrap();
    assert_eq!((lock.as_str(), mode, validity, unit.as_deref()), ("Enabled", Some(RetentionMode::from("GOVERNANCE")), Some(2), Some("YEARS")));
    assert_eq!(fake.last().q("object-lock"), Some(""));
    c.SetObjectLockConfig(&(), "bucket", DefaultRetention { mode: Some("COMPLIANCE".into()), validity: Some(30), unit: Some("DAYS") }).await.unwrap();
    assert!(fake.last().body_str().contains("<Mode>COMPLIANCE</Mode><Days>30</Days>"), "{}", fake.last().body_str());
    c.SetObjectLockConfig(&(), "bucket", DefaultRetention { mode: Some("COMPLIANCE".into()), validity: Some(1), unit: Some("years") }).await.unwrap();
    assert!(fake.last().body_str().contains("<Years>1</Years>"));
    c.SetObjectLockConfig(&(), "bucket", DefaultRetention { mode: None, validity: None, unit: None }).await.unwrap();
    assert!(!fake.last().body_str().contains("<Rule>"));
    // days and no rule
    let days = constant(Resp::xml(200, "<ObjectLockConfiguration><ObjectLockEnabled>Enabled</ObjectLockEnabled><Rule><DefaultRetention><Mode>COMPLIANCE</Mode><Days>7</Days></DefaultRetention></Rule></ObjectLockConfiguration>")).await;
    let (_, _, v, u) = client(&days).GetObjectLockConfig(&(), "bucket").await.unwrap();
    assert_eq!((v, u.as_deref()), (Some(7), Some("DAYS")));
    let bare = constant(Resp::xml(200, "<ObjectLockConfiguration><ObjectLockEnabled>Enabled</ObjectLockEnabled></ObjectLockConfiguration>")).await;
    let (l, m, v, u) = client(&bare).GetObjectLockConfig(&(), "bucket").await.unwrap();
    assert_eq!((l.as_str(), m, v, u), ("Enabled", None, None, None));
    assert!(c.GetObjectLockConfig(&(), "x").await.is_err());
    assert!(c.SetObjectLockConfig(&(), "x", DefaultRetention { mode: None, validity: None, unit: None }).await.is_err());
}

#[tokio::test]
async fn generic_bucket_sub_resources() {
    let fake = Fake::start(|r| match r.method.as_str() {
        "GET" => Resp::ok().body(b"<doc/>"),
        _ => Resp::new(204),
    })
    .await;
    let c = client(&fake);
    assert_eq!(c.GetBucketConfig(&(), "bucket", "cors").await.unwrap(), b"<doc/>");
    assert_eq!(fake.last().q("cors"), Some(""));
    c.SetBucketConfig(&(), "bucket", "cors", b"<x/>".to_vec()).await.unwrap();
    assert_eq!((fake.last().method.as_str(), fake.last().body_str().as_str()), ("PUT", "<x/>"));
    c.RemoveBucketConfig(&(), "bucket", "cors").await.unwrap();
    assert_eq!(fake.last().method, "DELETE");
    assert_eq!(c.GetBucketLifecycle(&(), "bucket").await.unwrap(), "<doc/>");
    c.SetBucketLifecycle(&(), "bucket", "<l/>").await.unwrap();
    assert_eq!((fake.last().q("lifecycle"), fake.last().body_str().as_str()), (Some(""), "<l/>"));
    assert_eq!(c.GetBucketReplication(&(), "bucket").await.unwrap(), "<doc/>");
    c.SetBucketReplication(&(), "bucket", "<r/>").await.unwrap();
    assert!(fake.last().has_query("replication"));
    assert_eq!(c.GetBucketPolicy(&(), "bucket").await.unwrap(), "<doc/>");
    c.SetBucketPolicy(&(), "bucket", "{\"Version\":1}").await.unwrap();
    assert_eq!((fake.last().method.as_str(), fake.last().q("policy")), ("PUT", Some("")));
    c.SetBucketPolicy(&(), "bucket", "").await.unwrap();
    assert_eq!(fake.last().method, "DELETE");
    for bad in ["x", ""] {
        assert!(c.GetBucketConfig(&(), bad, "cors").await.is_err());
        assert!(c.SetBucketConfig(&(), bad, "cors", vec![]).await.is_err());
        assert!(c.RemoveBucketConfig(&(), bad, "cors").await.is_err());
        assert!(c.SetBucketPolicy(&(), bad, "p").await.is_err());
    }
}

#[tokio::test]
async fn bucket_tagging_round_trip() {
    let fake = Fake::start(|r| {
        if r.method == "GET" {
            Resp::xml(200, "<Tagging><TagSet><Tag><Key>env</Key><Value>prod</Value></Tag></TagSet></Tagging>")
        } else {
            Resp::ok()
        }
    })
    .await;
    let c = client(&fake);
    let t = c.GetBucketTagging(&(), "bucket").await.unwrap();
    assert_eq!(t.ToMap().get("env").map(String::as_str), Some("prod"));
    let new = tags::MapToBucketTags(&[("a".to_string(), "b".to_string())].into()).unwrap();
    c.SetBucketTagging(&(), "bucket", &new).await.unwrap();
    assert!(fake.last().body_str().contains("<Key>a</Key><Value>b</Value>"));
    assert!(fake.last().has_query("tagging"));
    let bad = constant(Resp::ok().body(b"<Tagging><TagSet><Tag><Key>#</Key><Value>v</Value></Tag></TagSet></Tagging>")).await;
    assert!(client(&bad).GetBucketTagging(&(), "bucket").await.is_err());
}

#[tokio::test]
async fn anonymous_and_v2_clients_sign_accordingly() {
    let fake = constant(Resp::ok()).await;
    let anon = client_with(&fake, |o| o.Creds = credentials::NewStaticV4("", "", ""));
    anon.BucketExists(&(), "bucket").await.unwrap();
    assert!(fake.last().header("authorization").is_none());
    let v2 = client_with(&fake, |o| o.Creds = credentials::NewStaticV2(AK, SK, "session"));
    v2.BucketExists(&(), "bucket").await.unwrap();
    let r = fake.last();
    assert!(r.header("authorization").unwrap().starts_with("AWS AKIAIOSFODNN7EXAMPLE:"), "{:?}", r.header("authorization"));
    assert_eq!(r.header("x-amz-security-token"), Some("session"));
    assert!(r.header("date").is_some() || r.header("x-amz-date").is_some());
    // session tokens are signed on V4 as well
    let v4 = client_with(&fake, |o| o.Creds = credentials::NewStaticV4(AK, SK, "session"));
    v4.BucketExists(&(), "bucket").await.unwrap();
    assert_eq!(fake.last().header("x-amz-security-token"), Some("session"));
    // credentials that cannot be retrieved fail the call before any network traffic
    let n = fake.count();
    struct Broken;
    impl credentials::Provider for Broken {
        fn Retrieve(&self) -> anyhow::Result<credentials::Value> {
            Err(anyhow::anyhow!("no credentials"))
        }
        fn IsExpired(&self) -> bool {
            true
        }
    }
    let bad = client_with(&fake, |o| o.Creds = credentials::New(Box::new(Broken)));
    assert_eq!(bad.BucketExists(&(), "bucket").await.unwrap_err().to_string(), "no credentials");
    assert_eq!(fake.count(), n);
}
