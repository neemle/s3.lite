//! Object calls: stat, get (lazy reader, ranges, seeking), remove, copy, tagging, retention.
use crate::common::*;
use crate::fake::{Fake, Resp};
use s3lite_s3client::{ObjectRef};
use s3lite_s3client::{tags, Client, GetObjectOptions, to_error_response};

#[tokio::test]
async fn stat_object_rejects_malformed_responses_and_errors() {
    let bad_len = constant(Resp::ok().header("Content-Length", "11").header("Last-Modified", "not a date")).await;
    let error = client(&bad_len).stat_object(&(), "bucket", "o", GetObjectOptions::default()).await.unwrap_err();
    let er = to_error_response(&error);
    assert_eq!(er.code, "InternalError");
    assert!(er.message.contains("Last-Modified time format is invalid"), "{}", er.message);
    let missing = constant(Resp::new(404)).await;
    let error = client(&missing).stat_object(&(), "bucket", "o", GetObjectOptions::default()).await.unwrap_err();
    let er = to_error_response(&error);
    assert_eq!((er.code.as_str(), er.key.as_str(), er.bucket_name.as_str(), er.status_code), ("NoSuchKey", "o", "bucket", 404));
    let test_client = client(&missing);
    assert_eq!(to_error_response(&test_client.stat_object(&(), "x", "o", GetObjectOptions::default()).await.unwrap_err()).code, "InvalidBucketName");
    assert_eq!(to_error_response(&test_client.stat_object(&(), "bucket", "", GetObjectOptions::default()).await.unwrap_err()).code, "NoSuchKey");
}

#[tokio::test]
async fn stat_object_partial_returns_what_the_failed_response_carries() {
    let fake = Fake::start(|item| match item.q("versionId") {
        Some("dm") => Resp::new(405).header("x-amz-delete-marker", "true").header("x-amz-version-id", "dm"),
        Some("gone") => Resp::new(404).header("x-amz-version-id", "gone").header("x-minio-replication-ready", "true"),
        Some("bad") => Resp::ok().header("Content-Length", "1").header("Last-Modified", "garbage"),
        _ => Resp::ok().header("Content-Length", "3").header("ETag", "\"e\""),
    })
    .await;
    let test_client = client(&fake);
    let (i, entry) = test_client.stat_object_partial(&(), "bucket", "o", GetObjectOptions::default()).await;
    assert!(entry.is_none());
    assert_eq!((i.e_tag.as_str(), i.size), ("e", 3));
    let (i, entry) = test_client.stat_object_partial(&(), "bucket", "o", GetObjectOptions { version_id: "dm".into(), ..Default::default() }).await;
    assert_eq!(to_error_response(&entry.unwrap()).code, "MethodNotAllowed");
    assert!(i.is_delete_marker);
    assert_eq!(i.version_id, "dm");
    let (i, entry) = test_client.stat_object_partial(&(), "bucket", "o", GetObjectOptions { version_id: "gone".into(), ..Default::default() }).await;
    assert_eq!(to_error_response(&entry.unwrap()).code, "NoSuchKey");
    assert!(i.replication_ready);
    let (_, entry) = test_client.stat_object_partial(&(), "bucket", "o", GetObjectOptions { version_id: "bad".into(), ..Default::default() }).await;
    assert!(entry.is_some());
    let (_, entry) = test_client.stat_object_partial(&(), "x", "o", GetObjectOptions::default()).await;
    assert!(entry.is_some());
    let (_, entry) = test_client.stat_object_partial(&(), "bucket", "", GetObjectOptions::default()).await;
    assert!(entry.is_some());
    // a transport failure
    let down = Fake::start(|_| Resp::hang_up()).await;
    let (_, entry) = client(&down).stat_object_partial(&(), "bucket", "o", GetObjectOptions::default()).await;
    assert!(entry.is_some());
}

async fn tagging_fake() -> Fake {
    Fake::start(|value| {
        if value.method == "GET" {
            Resp::xml(200, "<Tagging><TagSet><Tag><Key>k</Key><Value>v</Value></Tag></TagSet></Tagging>")
        } else {
            Resp::new(204)
        }
    })
    .await
}

fn tags_to_put() -> tags::Tags {
    tags::map_to_object_tags(&[("a".to_string(), "b".to_string())].into()).unwrap()
}

async fn check_get_tagging_with_options(fake: &Fake, test_client: &Client) {
    let object_tagging = test_client.get_object_tagging(&(), "bucket", "o", s3lite_s3client::GetObjectTaggingOptions { version_id: "v".into(), internal: s3lite_s3client::AdvancedObjectTaggingOptions { replication_proxy_request: "yes".into() } }).await.unwrap();
    assert_eq!(object_tagging.to_map().get("k").map(String::as_str), Some("v"));
    let value = fake.last();
    assert_eq!((value.q("tagging"), value.q("versionId"), value.header("x-minio-source-proxy-request")), (Some(""), Some("v"), Some("yes")));
}

async fn check_put_and_remove_tagging_with_options(fake: &Fake, test_client: &Client, new: &tags::Tags) {
    test_client.put_object_tagging(&(), ObjectRef::new("bucket", "o"), new, s3lite_s3client::PutObjectTaggingOptions { version_id: "v2".into(), internal: s3lite_s3client::AdvancedObjectTaggingOptions { replication_proxy_request: "p".into() } }).await.unwrap();
    let value = fake.last();
    assert_eq!((value.method.as_str(), value.q("versionId"), value.header("x-minio-source-proxy-request")), ("PUT", Some("v2"), Some("p")));
    assert!(value.body_str().contains("<Key>a</Key><Value>b</Value>"));
    test_client.remove_object_tagging(&(), "bucket", "o", s3lite_s3client::RemoveObjectTaggingOptions { version_id: "v3".into(), internal: s3lite_s3client::AdvancedObjectTaggingOptions { replication_proxy_request: "q".into() } }).await.unwrap();
    let value = fake.last();
    assert_eq!((value.method.as_str(), value.q("versionId"), value.header("x-minio-source-proxy-request")), ("DELETE", Some("v3"), Some("q")));
}

async fn check_tagging_defaults(fake: &Fake, test_client: &Client, new: &tags::Tags) {
    // defaults carry no version or proxy header
    test_client.get_object_tagging(&(), "bucket", "o", Default::default()).await.unwrap();
    assert!(fake.last().header("x-minio-source-proxy-request").is_none());
    test_client.put_object_tagging(&(), ObjectRef::new("bucket", "o"), new, Default::default()).await.unwrap();
    test_client.remove_object_tagging(&(), "bucket", "o", Default::default()).await.unwrap();
    assert!(!fake.last().has_query("versionId"));
}

async fn check_tagging_bad_names(test_client: &Client, new: &tags::Tags) {
    for bad in [("x", "o"), ("bucket", "")] {
        assert!(test_client.get_object_tagging(&(), bad.0, bad.1, Default::default()).await.is_err());
        assert!(test_client.put_object_tagging(&(), ObjectRef::new(bad.0, bad.1), new, Default::default()).await.is_err());
        assert!(test_client.remove_object_tagging(&(), bad.0, bad.1, Default::default()).await.is_err());
    }
}

#[tokio::test]
async fn object_tagging_calls() {
    let fake = tagging_fake().await;
    let test_client = client(&fake);
    check_get_tagging_with_options(&fake, &test_client).await;
    let new = tags_to_put();
    check_put_and_remove_tagging_with_options(&fake, &test_client, &new).await;
    check_tagging_defaults(&fake, &test_client, &new).await;
    check_tagging_bad_names(&test_client, &new).await;
    let invalid = constant(Resp::ok().body(b"<Tagging><TagSet><Tag><Key>#</Key><Value>v</Value></Tag></TagSet></Tagging>")).await;
    assert!(client(&invalid).get_object_tagging(&(), "bucket", "o", Default::default()).await.is_err());
}

