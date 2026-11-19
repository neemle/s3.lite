//! Multipart uploads: create, upload, list, complete, abort and the refusals; UploadPartCopy.
use super::{gateway, run, Gateway, Reply, Req};
use http::StatusCode;

const MIB5: usize = 5 * 1024 * 1024;

async fn bucket(gw: &Gateway, stem: &str) -> String {
    let name = gw.bucket_name(stem);
    assert_eq!(Req::put(&name).send(gw).await.status, StatusCode::OK);
    name
}

async fn start(gw: &Gateway, target: &str) -> String {
    let created = Req::post(target).query("uploads", "").send(gw).await;
    assert_eq!(created.status, StatusCode::OK, "{}", created.shown());
    created.element("UploadId").expect("upload id")
}

async fn part(gw: &Gateway, target: &str, upload: &str, number: u32, data: Vec<u8>) -> Reply {
    Req::put(target).query("partNumber", &number.to_string()).query("uploadId", upload).body(data).send(gw).await
}

fn completion(parts: &[(u32, &str)]) -> String {
    let items: String = parts.iter().map(|(number, etag)| format!("<Part><PartNumber>{number}</PartNumber><ETag>{etag}</ETag></Part>")).collect();
    format!("<CompleteMultipartUpload>{items}</CompleteMultipartUpload>")
}

#[test]
fn an_upload_is_made_of_parts_listed_and_completed() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "mp").await;
        let target = format!("{name}/big");
        let upload = start(gw, &target).await;
        let first = part(gw, &target, &upload, 1, vec![b'a'; MIB5]).await;
        assert_eq!(first.status, StatusCode::OK, "{}", first.shown());
        let second = part(gw, &target, &upload, 2, b"tail".to_vec()).await;
        assert_eq!(second.status, StatusCode::OK, "{}", second.shown());
        let (e1, e2) = (first.header("etag").to_string(), second.header("etag").to_string());

        let parts = Req::get(&target).query("uploadId", &upload).send(gw).await;
        assert_eq!(parts.status, StatusCode::OK, "{}", parts.shown());
        assert_eq!(parts.text().matches("<Part>").count(), 2);
        let paged = Req::get(&target).query("uploadId", &upload).query("max-parts", "1").send(gw).await;
        assert_eq!(paged.element("IsTruncated").as_deref(), Some("true"), "{}", paged.shown());
        let after = Req::get(&target).query("uploadId", &upload).query("part-number-marker", "1").send(gw).await;
        assert_eq!(after.text().matches("<Part>").count(), 1, "{}", after.shown());

        let uploads = Req::get(&name).query("uploads", "").send(gw).await;
        assert!(uploads.text().contains(&upload), "{}", uploads.shown());
        let prefixed = Req::get(&name).query("uploads", "").query("prefix", "zzz").query("delimiter", "/").send(gw).await;
        assert_eq!(prefixed.status, StatusCode::OK, "{}", prefixed.shown());

        let done = Req::post(&target).query("uploadId", &upload).body(completion(&[(1, &e1), (2, &e2)])).send(gw).await;
        assert_eq!(done.status, StatusCode::OK, "{}", done.shown());
        assert!(done.element("ETag").unwrap_or_default().ends_with("-2&quot;") || done.text().contains("-2"), "{}", done.shown());
        let got = Req::get(&target).send(gw).await;
        assert_eq!(got.body.len(), MIB5 + 4);
        assert!(got.header("etag").contains("-2"), "{}", got.header("etag"));
        let second_part = Req::get(&target).query("partNumber", "2").send(gw).await;
        assert_eq!(second_part.body.as_ref(), b"tail");
        let gone = Req::get(&target).query("uploadId", &upload).send(gw).await;
        assert_eq!(gone.error_code(), "NoSuchUpload", "{}", gone.shown());
    });
}

#[test]
fn an_upload_can_be_aborted_and_the_refusals_are_specific() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "mpbad").await;
        let target = format!("{name}/obj");
        let upload = start(gw, &target).await;
        let tiny = part(gw, &target, &upload, 1, b"small".to_vec()).await;
        let etag = tiny.header("etag").to_string();
        let tiny2 = part(gw, &target, &upload, 2, b"small".to_vec()).await;
        let too_small = Req::post(&target).query("uploadId", &upload).body(completion(&[(1, &etag), (2, tiny2.header("etag"))])).send(gw).await;
        assert_eq!(too_small.error_code(), "EntityTooSmall", "{}", too_small.shown());
        let unordered = Req::post(&target).query("uploadId", &upload).body(completion(&[(2, tiny2.header("etag")), (1, &etag)])).send(gw).await;
        assert_eq!(unordered.error_code(), "InvalidPartOrder", "{}", unordered.shown());
        let unknown_part = Req::post(&target).query("uploadId", &upload).body(completion(&[(9, "\"00\"")])).send(gw).await;
        assert_eq!(unknown_part.error_code(), "InvalidPart", "{}", unknown_part.shown());
        let empty = Req::post(&target).query("uploadId", &upload).body("<CompleteMultipartUpload></CompleteMultipartUpload>").send(gw).await;
        assert!(empty.status.is_client_error(), "{}", empty.shown());
        let bad_number = part(gw, &target, &upload, 10001, b"x".to_vec()).await;
        assert_eq!(bad_number.error_code(), "InvalidArgument", "{}", bad_number.shown());
        let unknown_upload = part(gw, &target, "bogus-upload-id", 1, b"x".to_vec()).await;
        assert_eq!(unknown_upload.error_code(), "NoSuchUpload", "{}", unknown_upload.shown());
        let bad_class = Req::post(&target).query("uploads", "").header("x-amz-storage-class", "COLD").send(gw).await;
        assert_eq!(bad_class.error_code(), "InvalidStorageClass");
        let negative = Req::get(&target).query("uploadId", &upload).query("max-parts", "-1").send(gw).await;
        assert_eq!(negative.error_code(), "InvalidArgument", "{}", negative.shown());
        let marker = Req::get(&target).query("uploadId", &upload).query("part-number-marker", "-1").send(gw).await;
        assert_eq!(marker.error_code(), "InvalidArgument", "{}", marker.shown());
        let uploads = Req::get(&name).query("uploads", "").query("max-uploads", "-1").send(gw).await;
        assert_eq!(uploads.error_code(), "InvalidArgument", "{}", uploads.shown());
        let aborted = Req::delete(&target).query("uploadId", &upload).send(gw).await;
        assert_eq!(aborted.status, StatusCode::NO_CONTENT);
        let again = Req::delete(&target).query("uploadId", &upload).send(gw).await;
        assert_eq!(again.status, StatusCode::NO_CONTENT);
        let missing = Req::post("no-such-bucket-mp/obj").query("uploads", "").send(gw).await;
        assert_eq!(missing.error_code(), "NoSuchBucket");
        let lock_header = Req::post(&target).query("uploadId", "x").header("x-amz-object-lock-mode", "GOVERNANCE").body(completion(&[(1, "\"a\"")])).send(gw).await;
        assert!(lock_header.status.is_client_error(), "{}", lock_header.shown());
    });
}

#[test]
fn a_part_can_be_copied_from_an_object() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "mpcopy").await;
        let source = format!("{name}/source");
        let data: Vec<u8> = (0..MIB5 as u32 + 100).map(|n| (n % 200) as u8).collect();
        assert_eq!(Req::put(&source).body(data.clone()).send(gw).await.status, StatusCode::OK);
        let target = format!("{name}/copied");
        let upload = start(gw, &target).await;
        let whole = Req::put(&target)
            .query("partNumber", "1")
            .query("uploadId", &upload)
            .header("x-amz-copy-source", &format!("/{source}"))
            .header("x-amz-copy-source-range", &format!("bytes=0-{}", MIB5 - 1))
            .send(gw)
            .await;
        assert_eq!(whole.status, StatusCode::OK, "{}", whole.shown());
        let rest = Req::put(&target)
            .query("partNumber", "2")
            .query("uploadId", &upload)
            .header("x-amz-copy-source", &format!("/{source}"))
            .header("x-amz-copy-source-range", &format!("bytes={MIB5}-{}", MIB5 + 99))
            .send(gw)
            .await;
        assert_eq!(rest.status, StatusCode::OK, "{}", rest.shown());
        let (e1, e2) = (whole.element("ETag").unwrap(), rest.element("ETag").unwrap());
        let done = Req::post(&target).query("uploadId", &upload).body(completion(&[(1, &e1), (2, &e2)])).send(gw).await;
        assert_eq!(done.status, StatusCode::OK, "{}", done.shown());
        assert_eq!(Req::get(&target).send(gw).await.body.as_ref(), data.as_slice());
        let bad_range = Req::put(&target)
            .query("partNumber", "3")
            .query("uploadId", &upload)
            .header("x-amz-copy-source", &format!("/{source}"))
            .header("x-amz-copy-source-range", "bytes=oops")
            .send(gw)
            .await;
        assert!(bad_range.status.is_client_error(), "{}", bad_range.shown());
        let missing_source = Req::put(&target)
            .query("partNumber", "3")
            .query("uploadId", &upload)
            .header("x-amz-copy-source", &format!("/{name}/absent"))
            .send(gw)
            .await;
        assert!(missing_source.status.is_client_error(), "{}", missing_source.shown());
    });
}
