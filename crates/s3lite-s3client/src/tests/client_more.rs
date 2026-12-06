//! Corner cases of the client calls: answers that are no XML, version listing markers, partial content, upload options.
use crate::tests::common::{client, constant, core, rd};
use super::fake::{Fake, Resp};
use super::memstore::MemS3;
use crate::{to_error_response, GetObjectOptions, ListObjectsOptions, ListV2Args, ObjectRef, ObjectUpload, PutObjectOptions, UploadRef};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

async fn collect(mut receiver: tokio::sync::mpsc::Receiver<crate::ObjectInfo>) -> Vec<crate::ObjectInfo> {
    let mut out = Vec::new();
    while let Some(item) = receiver.recv().await {
        out.push(item);
    }
    out
}

#[tokio::test]
async fn answers_that_are_not_xml_documents_are_errors() {
    let garbage = constant(Resp::ok().body(b"<not closed")).await;
    let low_level = core(&garbage);
    assert!(low_level.copy_object(&(), ObjectRef::new("bucket", "a"), ObjectRef::new("bucket", "b"), Default::default()).await.is_err());
    assert!(low_level.new_multipart_upload(&(), "bucket", "o", Default::default()).await.is_err());
    assert!(low_level.complete_multipart_upload(&(), UploadRef::new("bucket", "o", "id"), vec![], Default::default()).await.is_err());
    assert!(low_level.list_objects_v2("bucket", ListV2Args::default()).await.is_err());
}

fn versions_page(truncated: bool, markers: &str) -> Resp {
    Resp::xml(200, &format!("<ListVersionsResult><IsTruncated>{truncated}</IsTruncated>{markers}<Version><Key>k</Key><VersionId>v</VersionId></Version></ListVersionsResult>"))
}

#[tokio::test]
async fn version_listings_continue_with_either_marker_and_end_on_the_last_page() {
    let pages = Arc::new(AtomicUsize::new(0));
    let seen = pages.clone();
    let fake = Fake::start(move |_| match seen.fetch_add(1, Ordering::SeqCst) {
        0 => versions_page(true, "<NextVersionIdMarker>v1</NextVersionIdMarker>"),
        1 => versions_page(true, "<NextKeyMarker>k2</NextKeyMarker>"),
        _ => versions_page(false, ""),
    })
    .await;
    let items = collect(client(&fake).list_objects(&(), "bucket", ListObjectsOptions { with_versions: true, recursive: true, ..Default::default() })).await;
    assert_eq!(items.len(), 3);
    let requests = fake.requests();
    assert_eq!((requests[1].query_value("version-id-marker"), requests[1].query_value("key-marker")), (Some("v1"), None));
    assert_eq!((requests[2].query_value("key-marker"), requests[2].query_value("version-id-marker")), (Some("k2"), None));
}

#[tokio::test]
async fn stat_object_partial_reads_partial_content_and_every_405() {
    let s3 = MemS3::start().await;
    s3.put("bucket/o", b"0123456789");
    let mut options = GetObjectOptions::default();
    options.set("Range", "bytes=0-3");
    let (info, error) = client(&s3.fake).stat_object_partial(&(), "bucket", "o", options).await;
    assert!(error.is_none() && info.size == 4, "206: {error:?}");
    // 405 means a delete marker only for a given version
    let fake = Fake::start(|request| if request.query_value("versionId").is_some() { Resp::new(405) } else { Resp::new(405).header("x-amz-delete-marker", "true") }).await;
    let c = client(&fake);
    let (_, error) = c.stat_object_partial(&(), "bucket", "o", GetObjectOptions::default()).await;
    assert_eq!(to_error_response(&error.unwrap()).code, "MethodNotAllowed");
    let (_, error) = c.stat_object_partial(&(), "bucket", "o", GetObjectOptions { version_id: "v".into(), ..Default::default() }).await;
    assert_eq!(to_error_response(&error.unwrap()).code, "MethodNotAllowed");
}

#[tokio::test]
async fn upload_options_choose_single_or_multipart_and_digests() {
    let s3 = MemS3::start().await;
    let c = client(&s3.fake);
    // multipart can be switched off even for a part size smaller than the object
    let options = PutObjectOptions { part_size: 1, disable_multipart: true, ..Default::default() };
    c.put_object(&(), ObjectUpload::new("bucket", "single", rd(b"12345".to_vec()), 5), options).await.unwrap();
    assert!(s3.state.lock().unwrap().uploads.is_empty());
    assert_eq!(s3.get("bucket/single").unwrap(), b"12345");
    // a digest the caller already computed is sent as it is
    let checksums = crate::PayloadChecksums::new("kAFQmDzST7DWlj99KOF/cg==", "");
    core(&s3.fake).put_object(&(), ObjectUpload::new("bucket", "digest", rd(b"abc".to_vec()), 3), checksums, PutObjectOptions { send_content_md5: true, ..Default::default() }).await.unwrap();
    assert_eq!(s3.fake.last().header("content-md5"), Some("kAFQmDzST7DWlj99KOF/cg=="));
}

#[test]
fn put_options_turn_into_headers() {
    let mut options = PutObjectOptions { content_type: "text/plain".into(), cache_control: "no-cache".into(), storage_class: "COLD".into(), user_tags: [("t".to_string(), "1".to_string())].into(), ..Default::default() };
    options.expires = super::utc("2030-01-02T03:04:05Z");
    options.retain_until_date = super::utc("2031-01-02T03:04:05Z");
    options.mode = crate::RetentionMode("GOVERNANCE".into());
    options.legal_hold = crate::LegalHoldStatus("ON".into());
    options.internal.source_m_time = super::utc("2024-05-06T07:08:09Z");
    options.internal.replication_request = true;
    options.internal.replication_validity_check = true;
    options.internal.source_e_tag = "etag".into();
    let header = options.header();
    for (name, value) in [
        ("Expires", "Wed, 02 Jan 2030 03:04:05 GMT"),
        ("X-Amz-Object-Lock-Mode", "GOVERNANCE"),
        ("X-Amz-Object-Lock-Retain-Until-Date", "2031-01-02T03:04:05Z"),
        ("X-Amz-Object-Lock-Legal-Hold", "ON"),
        ("X-Amz-Storage-Class", "COLD"),
        ("X-Amz-Tagging", "t=1"),
        ("X-S3lite-Source-Mtime", "2024-05-06T07:08:09Z"),
        ("X-S3lite-Source-Replication-Request", "true"),
        ("X-S3lite-Source-Replication-Check", "true"),
        ("X-S3lite-Source-Etag", "etag"),
    ] {
        assert_eq!(header.get(name).map(Vec::as_slice), Some(&[value.to_string()][..]), "{name}");
    }
}
