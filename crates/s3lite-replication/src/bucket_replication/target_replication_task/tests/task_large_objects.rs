use super::*;

#[tokio::test]
async fn a_version_larger_than_the_large_object_size_is_still_sent_to_a_throttled_target() {
    let (app, notices) = app_with_events();
    with_replication_state(app);
    app.repl.bucket_monitor.set_bandwidth_limit(SOURCE, ARN, 1024);
    let (target, wire) = remote(vec![accepted()]);
    let layer = Arc::new(SourceObjects::default());
    // A version of the large-object size, stored compressed: the size that tells a large
    // version from a small one is the logical one, while only a few compressed bytes are on disk.
    let mut object = source_object();
    object.size = MIN_LARGE_OBJ_SIZE;
    object.user_defined.insert(format!("{RESERVED_METADATA_PREFIX}compression"), COMPRESSION_ALGORITHM_V2.into());
    object.user_defined.insert(format!("{RESERVED_METADATA_PREFIX}actual-size"), BODY.len().to_string());
    layer.store(object.clone(), BODY);
    let info = ReplicateObjectInfo { size: MIN_LARGE_OBJ_SIZE, actual_size: BODY.len() as i64, ..task() };

    let result = send(app, &info, layer.clone(), &target).await;
    assert_eq!(result.replication_status, replication::COMPLETED.clone(), "{:?}", result.err);
    assert_eq!(result.size, BODY.len() as i64, "the target is told the stored size of the compressed version");
    assert_eq!(wire.take_requests().len(), 1, "the bandwidth limit of the target does not keep a large version from being sent");
    assert!(layer.closed.load(std::sync::atomic::Ordering::SeqCst));
    assert!(notices.0.lock().unwrap().is_empty());
}

/// The eTag of a version the source stored in parts: it carries the part count, so it is not a plain md5.
const PARTS_ETAG: &str = "5d41402abc4b2a76b9719d911017c592-2";

/// One part of a version the source stored in parts.
fn stored_part(number: usize, size: i64) -> ObjectPartInfo {
    ObjectPartInfo { number, size, actual_size: size, e_tag: format!("{number:032x}"), ..Default::default() }
}

#[tokio::test]
async fn a_version_the_source_stored_in_parts_is_replicated_to_the_target_in_parts() {
    let (app, notices) = app_with_events();
    with_replication_state(app);
    let (target, wire) = remote(vec![
        reply(StatusCode::OK, &[], "<InitiateMultipartUploadResult><UploadId>upload-1</UploadId></InitiateMultipartUploadResult>"),
        reply(StatusCode::OK, &[("etag", "\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\"")], ""),
        reply(StatusCode::OK, &[("etag", "\"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\"")], ""),
        reply(StatusCode::OK, &[], "<CompleteMultipartUploadResult><ETag>\"5d41402abc4b2a76b9719d911017c592-2\"</ETag></CompleteMultipartUploadResult>"),
    ]);
    let layer = Arc::new(SourceObjects::default());
    let mut object = source_object();
    object.e_tag = PARTS_ETAG.into();
    object.parts = vec![stored_part(1, 3), stored_part(2, 2)];
    layer.store(object, BODY);

    let result = send(app, &task(), layer.clone(), &target).await;
    assert_eq!(result.replication_status, replication::COMPLETED.clone(), "{:?}", result.err);
    assert_eq!(result.size, BODY.len() as i64);

    let requests = wire.take_requests();
    assert_eq!(requests.len(), 4, "the replica is given an upload, both parts of the version, and the completion");
    assert_eq!(requests[0].method(), Method::POST);
    assert!(requests[0].uri().query().unwrap_or_default().contains("uploads"), "a version stored in parts is not put to the replica in one request");
    assert_eq!(requests[1].method(), Method::PUT);
    assert_eq!(requests[1].uri().path(), TARGET_PATH);
    assert!(requests[1].uri().query().unwrap_or_default().contains("partNumber=1"), "the first part is sent on its own");
    assert_eq!(requests[1].body(), &b"hel"[..]);
    assert!(requests[2].uri().query().unwrap_or_default().contains("partNumber=2"), "the second part follows it");
    assert_eq!(requests[2].body(), &b"lo"[..]);
    assert_eq!(requests[3].method(), Method::POST);
    assert!(requests[3].uri().query().unwrap_or_default().contains("uploadId=upload-1"), "the completion closes the upload the replica opened");
    let completed = String::from_utf8_lossy(requests[3].body()).to_string();
    assert!(completed.contains("<PartNumber>1</PartNumber>") && completed.contains("<PartNumber>2</PartNumber>"), "the completion lists the parts the replica took: {completed}");
    assert!(layer.closed.load(std::sync::atomic::Ordering::SeqCst));
    assert!(notices.0.lock().unwrap().is_empty());
}
