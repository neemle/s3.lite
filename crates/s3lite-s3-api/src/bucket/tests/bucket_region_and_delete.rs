use super::*;

#[tokio::test]
async fn head_and_location_show_the_bucket_region_in_their_respective_forms() {
    let objects = || ScriptedObjects {
        bucket: Some(BucketInfo::default()),
        ..Default::default()
    };
    for (configured, head_value, location_value) in
        [("", "us-east-1", None), ("eu-west-1", "eu-west-1", Some("eu-west-1"))]
    {
        let head = HeadBucketInput {
            bucket: "bucket".into(),
            ..Default::default()
        };
        let (head, layer, _) = request(
            "HeadBucket",
            Method::HEAD,
            head,
            configured,
            objects(),
            ScriptPolicy::default(),
            ScriptMetadata::default(),
        );
        assert_eq!(
            head_bucket(head).await.unwrap().output.bucket_region.as_deref(),
            Some(head_value)
        );
        assert_eq!(layer.asked(), ["get_bucket_info bucket"]);

        let location = GetBucketLocationInput {
            bucket: "bucket".into(),
            ..Default::default()
        };
        let (location, layer, _) = request(
            "GetBucketLocation",
            Method::GET,
            location,
            configured,
            objects(),
            ScriptPolicy::default(),
            ScriptMetadata::default(),
        );
        assert_eq!(
            get_bucket_location(location)
                .await
                .unwrap()
                .output
                .location_constraint
                .as_ref()
                .map(BucketLocationConstraint::as_str),
            location_value,
        );
        assert_eq!(layer.asked(), ["get_bucket_info bucket"]);
    }
}

#[tokio::test]
async fn deleting_an_empty_bucket_uses_a_local_delete_and_announces_removal() {
    let input = DeleteBucketInput {
        bucket: "bucket".into(),
        ..Default::default()
    };
    let script = ScriptedObjects {
        bucket: Some(BucketInfo::default()),
        ..Default::default()
    };
    let (request, objects, notifier) = request(
        "DeleteBucket",
        Method::DELETE,
        input,
        "",
        script,
        ScriptPolicy::default(),
        ScriptMetadata::default(),
    );
    let resync = Arc::new(ResyncCleanup::default());
    Prepared::of(&request.extensions)
        .state
        .repl
        .replication_pool
        .set(Some(resync.clone()));

    Adapter.delete_bucket(request).await.unwrap();

    assert_eq!(objects.asked(), ["get_bucket_info bucket", "delete_bucket bucket"]);
    let options = &objects.deleted_buckets.lock()[0].1;
    assert_eq!(options.sr_delete_op, NO_OP);
    assert!(!options.force);
    assert_eq!(*resync.0.lock(), ["bucket"]);
    assert_eq!(
        *notifier.calls.lock(),
        [format!("deliver_entry {}", event::BUCKET_REMOVED)]
    );
}

#[tokio::test]
async fn deleting_a_nonempty_bucket_explains_version_cleanup_when_versioning_was_used() {
    for status in ["", "Enabled", "Suspended"] {
        let input = DeleteBucketInput {
            bucket: "bucket".into(),
            ..Default::default()
        };
        let script = ScriptedObjects {
            bucket: Some(BucketInfo::default()),
            bucket_not_empty: true,
            ..Default::default()
        };
        let metadata = ScriptMetadata {
            versioning: Some(Versioning {
                status: status.into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        let (request, _, notifier) = request(
            "DeleteBucket",
            Method::DELETE,
            input,
            "",
            script,
            ScriptPolicy::default(),
            metadata,
        );

        let error = Adapter.delete_bucket(request).await.unwrap_err();

        assert_eq!(error.code(), &S3ErrorCode::BucketNotEmpty);
        assert_eq!(
            error.message().unwrap().contains("delete all versions"),
            !status.is_empty()
        );
        assert!(notifier.calls.lock().is_empty());
    }
}

#[tokio::test]
async fn lookup_and_delete_of_a_missing_bucket_only_query_bucket_storage() {
    use s3lite_types::cmd::BucketNotFound;

    let missing = || ScriptedObjects {
        bucket_info_error: parking_lot::Mutex::new(Some(BucketNotFound { bucket: "bucket".into(), ..Default::default() }.into())),
        ..Default::default()
    };
    let (head, head_objects, head_events) = request(
        "HeadBucket", Method::HEAD, HeadBucketInput { bucket: "bucket".into(), ..Default::default() },
        "", missing(), ScriptPolicy::default(), ScriptMetadata::default(),
    );
    let (location, location_objects, location_events) = request(
        "GetBucketLocation", Method::GET, GetBucketLocationInput { bucket: "bucket".into(), ..Default::default() },
        "", missing(), ScriptPolicy::default(), ScriptMetadata::default(),
    );
    let (delete, delete_objects, delete_events) = request(
        "DeleteBucket", Method::DELETE, DeleteBucketInput { bucket: "bucket".into(), ..Default::default() },
        "", missing(), ScriptPolicy::default(), ScriptMetadata::default(),
    );

    let observations = [
        (Adapter.head_bucket(head).await.unwrap_err(), head_objects, head_events),
        (Adapter.get_bucket_location(location).await.unwrap_err(), location_objects, location_events),
        (Adapter.delete_bucket(delete).await.unwrap_err(), delete_objects, delete_events),
    ];
    for (error, objects, notifier) in observations {
        assert_eq!(error.code(), &S3ErrorCode::NoSuchBucket);
        assert_eq!(objects.asked(), ["get_bucket_info bucket"]);
        assert!(notifier.calls.lock().is_empty());
    }
}

#[tokio::test]
async fn a_bucket_can_be_deleted_when_background_replication_is_disabled() {
    let (request, objects, notifier) = request(
        "DeleteBucket", Method::DELETE, DeleteBucketInput { bucket: "bucket".into(), ..Default::default() },
        "", ScriptedObjects { bucket: Some(BucketInfo::default()), ..Default::default() },
        ScriptPolicy::default(), ScriptMetadata::default(),
    );
    Prepared::of(&request.extensions).state.repl.replication_pool.set(None);

    Adapter.delete_bucket(request).await.unwrap();

    assert_eq!(objects.asked(), ["get_bucket_info bucket", "delete_bucket bucket"]);
    assert_eq!(*notifier.calls.lock(), [format!("deliver_entry {}", event::BUCKET_REMOVED)]);
}
