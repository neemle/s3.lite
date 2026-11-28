use super::*;

fn full_object_crc() -> ObjectOptions {
    ObjectOptions {
        want_checksum: hash::new_checksum_string("CRC32", "AAAAAA=="),
        want_checksum_type: "FULL_OBJECT".into(),
        no_audit_log: true,
        ..Default::default()
    }
}

#[tokio::test]
async fn a_crc_upload_refuses_parts_with_missing_or_different_checksums() {
    let (set, _) = erasure_set();
    let options = full_object_crc();
    let started = set.new_multipart_upload(BUCKET, OBJECT, options.clone()).await.unwrap();
    assert_eq!((started.checksum_algo.as_str(), started.checksum_type.as_str()), ("CRC32", "FULL_OBJECT"));
    let upload = UploadRef::new(BUCKET, OBJECT, &started.upload_id);
    let part = PartRef { upload, part_id: 1 };
    let error = set.put_object_part(part, &mut upload_body(b""), options.clone()).await.unwrap_err();
    let missing = s3lite_errkit::find::<_, InvalidArgument>(&error).unwrap();
    assert!(missing.err.as_ref().unwrap().to_string().contains("checksum missing"));

    let mut body = empty_body_with_checksum("x-amz-checksum-sha256", "47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU=");
    let wrong = set.put_object_part(part, &mut body, options).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, InvalidArgument>(&wrong).is_some(), "{wrong:#}");
}

fn empty_body_with_checksum(header: &'static str, digest: &'static str) -> PutObjReader {
    let body = upload_body(b"");
    let mut headers = ::http::HeaderMap::new();
    headers.insert(header, ::http::HeaderValue::from_static(digest));
    body.reader.as_ref().unwrap().add_checksum_no_trailer(&headers, false).unwrap();
    body
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_empty_crc_upload_preserves_the_zero_byte_digest() {
    let (set, drives) = erasure_set();
    let options = full_object_crc();
    let started = set.new_multipart_upload(BUCKET, OBJECT, options.clone()).await.unwrap();
    let upload = UploadRef::new(BUCKET, OBJECT, &started.upload_id);
    let part = PartRef { upload, part_id: 1 };
    let mut body = empty_body_with_checksum("x-amz-checksum-crc32", "AAAAAA==");
    let uploaded = set.put_object_part(part, &mut body, options.clone()).await.unwrap();
    assert_eq!((uploaded.size, uploaded.checksum_crc32.as_str()), (0, "AAAAAA=="));
    let selected = [CompletePart { part_number: 1, e_tag: uploaded.e_tag, ..Default::default() }];
    let completed = set.complete_multipart_upload(upload, &selected, options).await.unwrap();
    assert_eq!(completed.size, 0);
    let file = drives[0].metadata(BUCKET, OBJECT).unwrap();
    let checksum = hash::checksum_from_bytes(file.checksum.as_deref().unwrap()).unwrap();
    assert_eq!(checksum.encoded, "AAAAAA==");
    assert_eq!(checksum.type_.obj_type(), "FULL_OBJECT");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_large_request_that_disconnects_early_never_publishes_a_part() {
    let (set, _) = erasure_set();
    let started = set.new_multipart_upload(BUCKET, OBJECT, ObjectOptions::default()).await.unwrap();
    let upload = UploadRef::new(BUCKET, OBJECT, &started.upload_id);
    let mut reader = upload_body_of_size(b"abc", BIG_FILE_THRESHOLD + 1);
    let error =
        set.put_object_part(PartRef { upload, part_id: 1 }, &mut reader, ObjectOptions::default()).await.unwrap_err();
    let incomplete = s3lite_errkit::find::<_, IncompleteBody>(&error).unwrap();
    assert_eq!((incomplete.bucket.as_str(), incomplete.object.as_str()), (BUCKET, OBJECT));
    let page = set
        .list_object_parts(upload, PartsPage { part_number_marker: 0, max_parts: 10 }, ObjectOptions::default())
        .await
        .unwrap();
    assert!(page.parts.is_empty());
}
#[test]
fn part_disagreement_refuses_an_etag_that_never_reached_quorum() {
    use super::PartsQuorum;

    let first = ObjectPartInfo { number: 3, e_tag: "900150983cd24fb0d6963f7d28e17f72".into(), ..Default::default() };
    let other = ObjectPartInfo { number: 3, e_tag: "4ed9407630eb1000c0f6b63842defa7d".into(), ..Default::default() };
    let paths = ["upload/data/part.3.meta".into()];
    let quorum = PartsQuorum {
        reported: vec![vec![Some(first.clone())], vec![Some(first)], vec![Some(other.clone())], vec![Some(other)]],
        part_meta_paths: &paths,
        part_numbers: &[3],
        read_quorum: 3,
    };
    let result = quorum.part_in_quorum(0);
    let error = obj_part_to_part_err(&result);
    assert_eq!(s3lite_errkit::find::<_, InvalidPart>(&error).unwrap().part_number, 3);
}
