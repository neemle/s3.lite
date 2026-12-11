use super::*;

#[tokio::test]
async fn callers_denied_tagging_cannot_read_tags_or_change_the_object() {
    let tags = tags::parse_object_tags("team=storage").unwrap();
    let objects = ScriptedObjects { object_tags: Some(tags), ..Default::default() };
    let input = GetObjectTaggingInput { bucket: "bucket".into(), key: "reports".into(), ..Default::default() };
    let deny = || ScriptPolicy { allow: false, ..Default::default() };
    let (request, objects, _) = crate::doubles_tests::request_with_metadata(
        "GetObjectTagging", ("bucket", "reports"), Method::GET, "/bucket/reports?tagging", headers(&[]),
        input, objects, deny(), ScriptMetadata::default(),
    );

    assert_eq!(Adapter.get_object_tagging(request).await.unwrap_err().code(), &S3ErrorCode::AccessDenied);
    assert_eq!(objects.asked(), ["get_object_tags bucket reports"]);

    for object in [Some(ObjectInfo { user_tags: "team=storage".into(), ..Default::default() }), None] {
        let (request, objects, _, notifier) = request_with_notifier(
            "PutObjectTagging", ("bucket", "reports"), Method::PUT, "/bucket/reports?tagging", headers(&[]),
            put_input(vec![tag("team", "archive")]), ScriptedObjects { object, ..Default::default() },
            deny(), ScriptMetadata::default(), ScriptNotifier::default(),
        );

        assert_eq!(Adapter.put_object_tagging(request).await.unwrap_err().code(), &S3ErrorCode::AccessDenied);
        assert_eq!(objects.asked(), ["get_object_info bucket reports"]);
        assert!(notifier.calls.lock().is_empty());
    }
}

#[tokio::test]
async fn delete_tagging_does_not_mutate_a_version_that_cannot_be_read() {
    let outcomes: [(Error, &str); 2] = [
        (VersionNotFound { bucket: "bucket".into(), object: "reports".into(), version_id: VERSION.into(), ..Default::default() }.into(), "NoSuchVersion"),
        (InsufficientReadQuorum::default().into(), "SlowDownRead"),
    ];
    let uri = format!("/bucket/reports?tagging&versionId={VERSION}");
    for (failure, code) in outcomes {
        let input = DeleteObjectTaggingInput {
            bucket: "bucket".into(), key: "reports".into(), version_id: Some(VERSION.into()), ..Default::default()
        };
        let script = ScriptedObjects { object_info_error: parking_lot::Mutex::new(Some(failure)), ..Default::default() };
        let (request, objects, notifier) = request("DeleteObjectTagging", Method::DELETE, &uri, input, script);

        assert_eq!(Adapter.delete_object_tagging(request).await.unwrap_err().code().as_str(), code);
        assert_eq!(objects.asked(), ["get_object_info bucket reports"]);
        assert!(notifier.calls.lock().is_empty());
    }
}

#[tokio::test]
async fn tag_mutations_report_storage_failure_without_notifying_success() {
    let script = || ScriptedObjects {
        object: Some(ObjectInfo::default()),
        tag_write_error: parking_lot::Mutex::new(Some(InsufficientWriteQuorum::default().into())),
        ..Default::default()
    };
    let (put, objects, notifier) = request(
        "PutObjectTagging", Method::PUT, "/bucket/reports?tagging", put_input(vec![tag("team", "archive")]), script(),
    );

    assert_eq!(Adapter.put_object_tagging(put).await.unwrap_err().code().as_str(), "SlowDownWrite");
    assert_eq!(objects.asked(), ["get_object_info bucket reports", "put_object_tags reports team=archive"]);
    assert!(notifier.calls.lock().is_empty());

    let input = DeleteObjectTaggingInput { bucket: "bucket".into(), key: "reports".into(), ..Default::default() };
    let (delete, objects, notifier) = request("DeleteObjectTagging", Method::DELETE, "/bucket/reports?tagging", input, script());

    assert_eq!(Adapter.delete_object_tagging(delete).await.unwrap_err().code().as_str(), "SlowDownWrite");
    assert_eq!(objects.asked(), ["get_object_info bucket reports", "delete_object_tags bucket reports"]);
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn tagging_the_null_version_stores_a_tagging_timestamp_without_announcing_a_version() {
    let script = ScriptedObjects {
        object: Some(ObjectInfo { version_id: NULL_VERSION_ID.into(), ..Default::default() }),
        written: ObjectInfo { version_id: NULL_VERSION_ID.into(), ..Default::default() },
        ..Default::default()
    };
    let (request, objects, _) = request(
        "PutObjectTagging", Method::PUT, "/bucket/reports?tagging&versionId=null",
        put_input(vec![tag("team", "archive")]), script,
    );

    let out = Adapter.put_object_tagging(request).await.unwrap().output;

    assert!(out.version_id.is_none());
    let options = objects.tag_options.lock();
    let [options] = options.as_slice() else { panic!("expected one tagging write") };
    assert_eq!(options.version_id, NULL_VERSION_ID);
    let tagging = format!("{RESERVED_METADATA_PREFIX_LOWER}{TAGGING_TIMESTAMP}");
    assert!(s3lite_time::Timestamp::parse_rfc3339(&options.user_defined[&tagging]).is_ok());
}
