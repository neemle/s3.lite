use super::*;

#[test]
fn suspending_a_bucket_without_lock_or_replication_is_stored() {
    let meta = ScriptMetadata {
        object_lock_retention: Some(objectlock::Retention::default()),
        replication_missing: true,
        ..Default::default()
    };
    let (request, meta) = asked("PutBucketVersioning", http::Method::PUT, "/bucket?versioning", put(status("Suspended")), meta);
    s3lite_rt::block_on(put_bucket_versioning(request)).expect("a bucket with nothing depending on its versions can be suspended");
    let written = meta.written.lock();
    assert_eq!(written.len(), 1);
    let document = String::from_utf8(written[0].2.clone()).expect("the stored configuration is XML text");
    assert!(document.contains("<Status>Suspended</Status>"), "{document}");
}

#[tokio::test]
async fn suspending_requires_readable_bucket_protection_configuration() {
    use crate::ctx::Prepared;

    for unreadable_lock in [true, false] {
        let (request, metadata) = asked(
            "PutBucketVersioning", http::Method::PUT, "/bucket?versioning", put(status("Suspended")),
            ScriptMetadata {
                object_lock_retention: Some(objectlock::Retention::default()),
                replication_missing: true,
                ..Default::default()
            },
        );
        let state = Prepared::of(&request.extensions).state;
        let unreadable = Arc::new(ScriptMetadata { fail: Some("bucket protection metadata lost read quorum".into()), ..Default::default() });
        if unreadable_lock {
            state.buckets.bucket_object_lock_sys.svc_set(Some(unreadable.clone()));
        } else {
            state.buckets.bucket_metadata_sys.svc_set(Some(unreadable.clone()));
        }

        let error = Adapter.put_bucket_versioning(request).await.unwrap_err();

        assert_eq!(error.code(), &S3ErrorCode::InternalError);
        let required = if unreadable_lock { "get_object_lock_retention" } else { "get_replication_config" };
        assert_eq!(*unreadable.calls.lock(), [required]);
        assert!(metadata.written.lock().is_empty());
        assert!(unreadable.written.lock().is_empty());
    }
}

#[test]
fn a_metadata_system_that_refuses_the_change_is_an_internal_error() {
    let meta = ScriptMetadata { write_fail: Some("the metadata volume is gone".to_string()), ..Default::default() };
    let (request, meta) = asked("PutBucketVersioning", http::Method::PUT, "/bucket?versioning", put(status("Enabled")), meta);
    let error = s3lite_rt::block_on(put_bucket_versioning(request)).expect_err("the new state has to reach the metadata of the bucket");
    assert_eq!(error.code(), &S3ErrorCode::InternalError);
    assert!(meta.written.lock().is_empty());
}
