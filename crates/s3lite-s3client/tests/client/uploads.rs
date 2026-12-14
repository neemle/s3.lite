//! Uploads: one request for a small object, parts for a large one or one of unknown size, and the calls of the parts.
use crate::endpoint::{client, constant, core, document};
use s3lite_s3client::{CompletePart, LegalHoldStatus, ObjectUpload, PartUpload, PayloadChecksums};
use s3lite_s3client::{PutObjectOptions, PutObjectPartOptions, RetentionMode, UploadRef, encrypt};
use s3lite_testkit::scripted_http::{Fake, Req, Resp};
use std::io::Cursor;

const PART: usize = 5 * 1024 * 1024;

fn upload(content: &[u8], size: i64) -> ObjectUpload<'static, Cursor<Vec<u8>>> {
    ObjectUpload::new("photos", "note", Cursor::new(content.to_vec()), size)
}

/// Answers the calls of an upload in parts; a part of the given number fails.
fn parts(request: &Req, failing: Option<&str>) -> Resp {
    if request.method == "DELETE" {
        return Resp::new(204);
    }
    if request.has_query("uploads") {
        return document("InitiateMultipartUploadResult", "<UploadId>id-1</UploadId>");
    }
    match request.query_value("partNumber") {
        Some(number) if Some(number) == failing => Resp::error(400, "InvalidPart", "refused"),
        Some(number) => Resp::ok().header("ETag", &format!("\"part-{number}\"")),
        None => document(
            "CompleteMultipartUploadResult",
            "<ETag>\"whole\"</ETag><Location>here</Location>",
        ),
    }
}

fn stored() -> Resp {
    Resp::ok().header("ETag", "\"one\"").header("x-amz-version-id", "v1")
}

/// Options that split an upload into parts of the smallest size.
fn in_small_parts() -> PutObjectOptions {
    PutObjectOptions {
        part_size: PART as u64,
        ..Default::default()
    }
}

fn options_of_every_header() -> PutObjectOptions {
    let mut options = PutObjectOptions {
        content_type: "text/plain".into(),
        content_encoding: "identity".into(),
        content_disposition: "inline".into(),
        content_language: "en".into(),
        cache_control: "no-cache".into(),
        storage_class: "STANDARD".into(),
        mode: RetentionMode("GOVERNANCE".into()),
        retain_until_date: s3lite_time::Timestamp::now(),
        expires: s3lite_time::Timestamp::now(),
        legal_hold: LegalHoldStatus("ON".into()),
        server_side_encryption: Some(encrypt::new_sse()),
        send_content_md5: true,
        ..Default::default()
    };
    options.user_metadata.insert("owner".into(), "carol".into());
    options.user_tags.insert("colour".into(), "red".into());
    options.internal.replication_request = true;
    options.internal.source_version_id = "0f8fad5b-d9cb-469f-a165-70867728950e".into();
    options.internal.source_e_tag = "e0".into();
    options
}

#[tokio::test(flavor = "multi_thread")]
async fn a_small_object_is_one_request_with_its_headers() {
    let fake = constant(stored()).await;
    let info = client(&fake)
        .put_object(&(), upload(b"hello", 5), options_of_every_header())
        .await
        .unwrap();
    assert_eq!((info.e_tag.as_str(), info.size, fake.count()), ("one", 5, 1));
    let request = fake.last();
    for name in [
        "content-type",
        "cache-control",
        "content-md5",
        "x-amz-meta-owner",
        "x-amz-tagging",
    ] {
        assert!(request.header(name).is_some(), "{name}");
    }
    let checksums = PayloadChecksums::new("XUFAKrxLKna5cZ2REBfFkg==", "UNSIGNED-PAYLOAD");
    core(&fake)
        .put_object(&(), upload(b"hello", 5), checksums, PutObjectOptions::default())
        .await
        .unwrap();
    let whole = PutObjectOptions {
        disable_multipart: true,
        disable_content_sha256: true,
        ..Default::default()
    };
    client(&fake).put_object(&(), upload(b"hello", 5), whole).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_object_that_does_not_fit_one_part_goes_in_parts() {
    let content = vec![7u8; PART + 1];
    for size in [content.len() as i64, -1] {
        let fake = Fake::start(|request| parts(request, None)).await;
        let info = client(&fake)
            .put_object(&(), upload(&content, size), in_small_parts())
            .await
            .unwrap();
        assert_eq!((info.e_tag.as_str(), fake.count()), ("whole", 4));
    }
    let fake = Fake::start(|request| parts(request, None)).await;
    let empty = client(&fake)
        .put_object(&(), upload(b"", -1), in_small_parts())
        .await
        .unwrap();
    assert_eq!(empty.e_tag, "whole");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_part_aborts_the_upload() {
    let content = vec![7u8; PART + 1];
    for size in [content.len() as i64, -1] {
        let fake = Fake::start(|request| parts(request, Some("2"))).await;
        let result = client(&fake)
            .put_object(&(), upload(&content, size), in_small_parts())
            .await;
        assert!(result.is_err());
        assert!(fake.requests().iter().any(|request| request.method == "DELETE"));
    }
    let fake = Fake::start(|request| parts(request, None)).await;
    let short = client(&fake)
        .put_object(&(), upload(b"short", PART as i64 * 2), in_small_parts())
        .await;
    assert!(short.is_err(), "the reader ends before its size");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_size_that_cannot_be_sent_is_refused() {
    let fake = constant(stored()).await;
    let options = PutObjectOptions {
        disable_multipart: true,
        ..Default::default()
    };
    assert!(client(&fake).put_object(&(), upload(b"x", -1), options).await.is_err());
    assert_eq!(fake.count(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_calls_of_an_upload_in_parts_are_their_own_requests() {
    let fake = Fake::start(|request| parts(request, None)).await;
    let core = core(&fake);
    let id = core
        .new_multipart_upload(&(), "photos", "note", options_of_every_header())
        .await
        .unwrap();
    assert_eq!(id, "id-1");
    let target = UploadRef::new("photos", "note", &id);
    let part = PartUpload::new(target, 1, Cursor::new(b"hello".to_vec()), 5);
    let options = PutObjectPartOptions {
        sse: Some(encrypt::new_ssec(&[1; 32]).unwrap()),
        ..Default::default()
    };
    let part = core.put_object_part(&(), part, options).await.unwrap();
    assert_eq!((part.e_tag.as_str(), part.size), ("part-1", 5));
    let done = vec![CompletePart {
        part_number: 1,
        e_tag: part.e_tag,
        ..Default::default()
    }];
    let target = UploadRef::new("photos", "note", &id);
    let info = core
        .complete_multipart_upload(&(), target, done, PutObjectOptions::default())
        .await
        .unwrap();
    assert_eq!(info.e_tag, "whole");
    core.abort_multipart_upload(&(), "photos", "note", &id).await.unwrap();
}
