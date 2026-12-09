use super::*;

#[tokio::test]
async fn cors_writes_release_the_metadata_lock_when_saving_fails() {
    let unavailable = || ScriptMetadata {
        write_fail: Some("metadata volume unavailable".into()),
        ..Default::default()
    };
    let config = CORSConfiguration {
        cors_rules: vec![rule("GET")],
    };
    let length = to_xml(&config).len() as u64;
    let (put, objects, script) = put(config, Some(length), unavailable());
    assert_eq!(
        Adapter.put_bucket_cors(put).await.unwrap_err().code(),
        &S3ErrorCode::InternalError
    );
    assert!(script.saved.lock().is_empty());
    assert_eq!(*objects.locker.calls.lock(), ["get_lock", "unlock_exclusive"]);

    let input = DeleteBucketCorsInput {
        bucket: "bucket".into(),
        ..Default::default()
    };
    let (delete, objects, script) = request("DeleteBucketCors", Method::DELETE, headers(&[]), input, unavailable());
    assert_eq!(
        Adapter.delete_bucket_cors(delete).await.unwrap_err().code(),
        &S3ErrorCode::InternalError
    );
    assert!(script.saved.lock().is_empty());
    assert_eq!(*objects.locker.calls.lock(), ["get_lock", "unlock_exclusive"]);
}
