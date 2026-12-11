use super::*;

pub(super) const VERSION: &str = "c58f7ee6-c888-456a-b8fb-4869f402f985";

pub(super) fn request(
    entries: &[(&str, Option<&str>)],
    quiet: bool,
    objects: ScriptedObjects,
) -> (S3Request<DeleteObjectsInput>, Arc<ScriptedObjects>, Arc<ScriptNotifier>) {
    request_configured(entries, quiet, objects, ScriptPolicy::default(), bucket_metadata())
}

pub(super) fn bucket_metadata() -> ScriptMetadata {
    ScriptMetadata {
        versioning: Some(Versioning::default()),
        object_lock_retention: Some(Retention::default()),
        ..Default::default()
    }
}

pub(super) fn request_configured(
    entries: &[(&str, Option<&str>)],
    quiet: bool,
    objects: ScriptedObjects,
    policy: ScriptPolicy,
    metadata: ScriptMetadata,
) -> (S3Request<DeleteObjectsInput>, Arc<ScriptedObjects>, Arc<ScriptNotifier>) {
    let delete = Delete {
        objects: entries
            .iter()
            .map(|(key, version)| ObjectIdentifier {
                key: (*key).to_owned(),
                version_id: version.map(str::to_owned),
                ..Default::default()
            })
            .collect(),
        quiet: Some(quiet),
    };
    let xml = to_xml(&delete);
    let length = xml.len().to_string();
    let digest = STANDARD.encode(Md5::digest(&xml));
    let input = DeleteObjectsInput::builder()
        .bucket("bucket".into())
        .delete(delete)
        .build()
        .unwrap();
    let (mut request, objects, _, notifier) = request_with_notifier(
        "DeleteObjects",
        ("bucket", ""),
        Method::POST,
        "/bucket?delete",
        headers(&[("content-md5", &digest), ("content-length", &length)]),
        input,
        objects,
        policy,
        metadata,
        ScriptNotifier::default(),
    );
    let state = Prepared::of(&request.extensions).state;
    state
        .tiers
        .tier_config_mgr
        .svc_set(Some(Arc::new(new_tier_config_mgr(&state.repl, state.host_ports()))));
    request.extensions.insert(RawBody(Bytes::from(xml)));
    (request, objects, notifier)
}

#[tokio::test]
async fn a_decoded_delete_document_with_the_wrong_digest_does_not_delete_any_key() {
    let (mut request, objects, notifier) = request(&[("report", None)], false, ScriptedObjects::default());
    let wire = [b"\n".as_slice(), &to_xml(&request.input.delete)].concat();
    request.extensions.insert(RawBody(Bytes::from(wire)));

    let error = Adapter.delete_objects(request).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::BadDigest);
    assert!(objects.asked().is_empty());
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn a_duplicate_delete_is_reported_twice_but_deleted_and_announced_once() {
    let script = ScriptedObjects {
        deleted: vec![DeletedObject {
            object_name: "report".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    let (request, objects, notifier) = request(&[("report", None), ("report", None)], false, script);

    let output = Adapter.delete_objects(request).await.unwrap().output;

    let deleted = output.deleted.unwrap();
    assert_eq!(deleted.len(), 2);
    assert!(deleted.iter().all(|entry| entry.key.as_deref() == Some("report")));
    assert!(output.errors.is_none());
    assert_eq!(objects.asked(), ["delete_objects bucket 1"]);
    assert_eq!(objects.bulk_deletes.lock()[0][0].object_name, "report");
    assert_eq!(
        *notifier.calls.lock(),
        [format!("deliver_entry {}", event::OBJECT_REMOVED_DELETE)]
    );
}

#[tokio::test]
async fn a_named_version_is_deleted_individually_and_quiet_replies_keep_per_key_errors() {
    let entries = [("archived", Some(VERSION)), ("invalid-version", Some("yesterday"))];
    let (request, objects, notifier) = request(&entries, true, ScriptedObjects::default());

    let output = Adapter.delete_objects(request).await.unwrap().output;

    assert!(output.deleted.is_none());
    let errors = output.errors.unwrap();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].key.as_deref(), Some("invalid-version"));
    assert_eq!(errors[0].version_id.as_deref(), Some("yesterday"));
    assert_eq!(errors[0].code.as_deref(), Some("NoSuchVersion"));
    assert_eq!(objects.asked(), ["delete_object bucket archived"]);
    assert_eq!(
        *notifier.calls.lock(),
        [format!("deliver_entry {}", event::OBJECT_REMOVED_DELETE)]
    );
}

#[tokio::test]
async fn deleting_from_a_bucket_removed_after_metadata_lookup_returns_no_such_bucket() {
    let script = ScriptedObjects {
        deleted: vec![DeletedObject {
            object_name: "report".into(),
            ..Default::default()
        }],
        delete_errors: parking_lot::Mutex::new(vec![Some(
            BucketNotFound {
                bucket: "bucket".into(),
                ..Default::default()
            }
            .into(),
        )]),
        ..Default::default()
    };
    let (request, objects, notifier) = request(&[("report", None)], false, script);

    let error = Adapter.delete_objects(request).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::NoSuchBucket);
    assert_eq!(objects.asked(), ["delete_objects bucket 1"]);
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn a_batch_does_not_delete_any_keys_when_retention_configuration_cannot_be_read() {
    let (request, objects, notifier) = request_configured(
        &[("report", None), ("archive", Some(VERSION))], false, ScriptedObjects::default(),
        ScriptPolicy::default(), bucket_metadata(),
    );
    let state = Prepared::of(&request.extensions).state;
    state.buckets.bucket_object_lock_sys.svc_set(Some(Arc::new(ScriptMetadata {
        fail: Some("object lock metadata read quorum lost".into()), ..Default::default()
    })));

    let error = Adapter.delete_objects(request).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::InternalError);
    assert!(objects.asked().is_empty());
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn a_bulk_write_failure_becomes_an_error_for_only_the_failed_key() {
    let script = ScriptedObjects {
        deleted: vec![
            DeletedObject {
                object_name: "first".into(),
                ..Default::default()
            },
            DeletedObject {
                object_name: "second".into(),
                ..Default::default()
            },
        ],
        delete_errors: parking_lot::Mutex::new(vec![None, Some(anyhow::anyhow!("volume disconnected"))]),
        ..Default::default()
    };
    let (request, objects, notifier) = request(&[("first", None), ("second", None)], false, script);

    let output = Adapter.delete_objects(request).await.unwrap().output;

    let deleted = output.deleted.unwrap();
    assert_eq!(deleted[0].key.as_deref(), Some("first"));
    assert_eq!(deleted.len(), 1);
    let errors = output.errors.unwrap();
    assert_eq!(errors[0].key.as_deref(), Some("second"));
    assert_eq!(errors[0].code.as_deref(), Some("InternalError"));
    assert_eq!(errors.len(), 1);
    assert_eq!(objects.asked(), ["delete_objects bucket 2"]);
    assert_eq!(
        *notifier.calls.lock(),
        [format!("deliver_entry {}", event::OBJECT_REMOVED_DELETE)]
    );
}

#[tokio::test]
async fn an_empty_batch_or_more_than_a_thousand_keys_is_rejected_before_storage() {
    let too_many = vec![("report", None); MAX_OBJECTS + 1];
    for entries in [&[][..], &too_many] {
        let (request, objects, notifier) = request(entries, false, ScriptedObjects::default());

        let error = Adapter.delete_objects(request).await.unwrap_err();

        assert_eq!(error.code(), &S3ErrorCode::MalformedXML);
        assert!(objects.asked().is_empty());
        assert!(notifier.calls.lock().is_empty());
    }
}

#[tokio::test]
async fn a_batch_with_an_oversized_body_cannot_delete_any_key() {
    let (mut request, objects, notifier) = request(&[("report", None)], false, ScriptedObjects::default());
    let prepared = request.extensions.get_mut::<Prepared>().unwrap();
    Arc::make_mut(&mut prepared.head).content_length = MAX_BODY + 1;
    request.extensions.remove::<RawBody>();

    let error = Adapter.delete_objects(request).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::EntityTooLarge);
    assert!(objects.asked().is_empty());
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn permission_to_delete_the_latest_version_does_not_allow_deleting_a_named_version() {
    let entries = [("current", None), ("history", Some(VERSION))];
    let script = ScriptedObjects {
        deleted: vec![DeletedObject {
            object_name: "current".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    let policy = ScriptPolicy {
        only: Some(vec![policy::DELETE_OBJECT_ACTION]),
        ..Default::default()
    };
    let (request, objects, notifier) = request_configured(&entries, false, script, policy, bucket_metadata());

    let output = Adapter.delete_objects(request).await.unwrap().output;

    assert_eq!(output.deleted.unwrap()[0].key.as_deref(), Some("current"));
    let errors = output.errors.unwrap();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].key.as_deref(), Some("history"));
    assert_eq!(errors[0].code.as_deref(), Some("AccessDenied"));
    assert_eq!(objects.asked(), ["delete_objects bucket 1"]);
    assert_eq!(notifier.calls.lock().len(), 1);
}
