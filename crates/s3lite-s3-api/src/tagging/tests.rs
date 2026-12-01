use super::*;
use crate::doubles_tests::{
    ScriptMetadata, ScriptNotifier, ScriptPolicy, ScriptedObjects, headers, request_with_notifier,
};
use crate::s3::Adapter;
use http::Method;
use s3lite_types::cmd::{InsufficientReadQuorum, InsufficientWriteQuorum, ObjectNotFound, VersionNotFound};
use s3s::dto::{GetObjectTaggingInput, Tag};
use s3s::{S3, S3ErrorCode};

const VERSION: &str = "c58f7ee6-c888-456a-b8fb-4869f402f985";

fn tag(key: &str, value: &str) -> Tag {
    Tag {
        key: Some(key.to_owned()),
        value: Some(value.to_owned()),
    }
}

fn request<T>(
    api: &str,
    method: Method,
    uri: &str,
    input: T,
    objects: ScriptedObjects,
) -> (S3Request<T>, Arc<ScriptedObjects>, Arc<ScriptNotifier>) {
    let (request, objects, _, notifier) = request_with_notifier(
        api,
        ("bucket", "reports"),
        method,
        uri,
        headers(&[]),
        input,
        objects,
        ScriptPolicy::default(),
        ScriptMetadata::default(),
        ScriptNotifier::default(),
    );
    (request, objects, notifier)
}

#[tokio::test]
async fn get_tagging_sorts_stored_tags_and_reports_the_requested_version() {
    let input = GetObjectTaggingInput {
        bucket: "bucket".into(),
        key: "reports".into(),
        version_id: Some(VERSION.into()),
        ..Default::default()
    };
    let objects = ScriptedObjects {
        object_tags: Some(tags::parse_object_tags("team=storage&area=archive").unwrap()),
        ..Default::default()
    };
    let (request, objects, _) = request(
        "GetObjectTagging",
        Method::GET,
        &format!("/bucket/reports?tagging&versionId={VERSION}"),
        input,
        objects,
    );

    let output = Adapter.get_object_tagging(request).await.unwrap().output;

    assert_eq!(output.tag_set, [tag("area", "archive"), tag("team", "storage")]);
    assert_eq!(output.version_id.as_deref(), Some(VERSION));
    assert_eq!(objects.asked(), ["get_object_tags bucket reports"]);
}

#[tokio::test]
async fn an_untagged_object_has_an_empty_tag_set() {
    let input = GetObjectTaggingInput {
        bucket: "bucket".into(),
        key: "reports".into(),
        ..Default::default()
    };
    let (request, objects, _) = request(
        "GetObjectTagging",
        Method::GET,
        "/bucket/reports?tagging",
        input,
        ScriptedObjects::default(),
    );

    let output = Adapter.get_object_tagging(request).await.unwrap().output;

    assert!(output.tag_set.is_empty());
    assert!(output.version_id.is_none());
    assert_eq!(objects.asked(), ["get_object_tags bucket reports"]);
}

fn put_input(tags: Vec<Tag>) -> PutObjectTaggingInput {
    PutObjectTaggingInput::builder()
        .bucket("bucket".into())
        .key("reports".into())
        .tagging(Tagging { tag_set: tags })
        .build()
        .unwrap()
}

#[tokio::test]
async fn tagging_operations_refuse_an_invalid_version_before_reading_or_mutating_tags() {
    use crate::ctx::Prepared;
    use axum::body::Body;
    use http::StatusCode;
    use tower::ServiceExt as _;

    const URI: &str = "/bucket/reports?tagging&versionId=invalid-version";
    const TAGS: &str = "<Tagging><TagSet><Tag><Key>team</Key><Value>archive</Value></Tag></TagSet></Tagging>";
    let (template, objects, notifier) = request(
        "GetObjectTagging", Method::GET, URI, (), ScriptedObjects::default(),
    );
    let state = Prepared::of(&template.extensions).state;
    let stack = crate::stack::build(state, crate::front::service(state));
    for method in [Method::GET, Method::PUT, Method::DELETE] {
        let mut incoming = http::Request::builder().method(method.clone()).uri(URI).header("host", "s3.example");
        let body = if method == Method::PUT {
            incoming = incoming.header("content-type", "application/xml").header("content-length", TAGS.len());
            Body::from(TAGS)
        } else {
            Body::empty()
        };

        let response = stack.clone().oneshot(incoming.body(body).unwrap()).await.unwrap();

        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{method}");
        let bytes = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();
        let document = std::str::from_utf8(&bytes).unwrap();
        assert!(document.contains("<Code>InvalidArgument</Code>"), "{method}: {document}");
        assert!(document.contains("Invalid version id specified"), "{method}: {document}");
    }
    assert!(objects.asked().is_empty());
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn put_tagging_encodes_the_tag_value_and_announces_the_write() {
    let objects = ScriptedObjects {
        object: Some(ObjectInfo::default()),
        written: ObjectInfo {
            version_id: VERSION.into(),
            ..Default::default()
        },
        ..Default::default()
    };
    let input = put_input(vec![tag("team", "object storage")]);
    let (request, objects, notifier) = request(
        "PutObjectTagging",
        Method::PUT,
        "/bucket/reports?tagging",
        input,
        objects,
    );

    let output = Adapter.put_object_tagging(request).await.unwrap().output;

    assert_eq!(output.version_id.as_deref(), Some(VERSION));
    assert_eq!(
        objects.asked(),
        [
            "get_object_info bucket reports",
            "put_object_tags reports team=object+storage"
        ]
    );
    assert_eq!(
        *notifier.calls.lock(),
        [format!("deliver_entry {}", event::OBJECT_CREATED_PUT_TAGGING)]
    );
}

#[tokio::test]
async fn put_tagging_rejects_duplicate_keys_before_looking_up_the_object() {
    let input = put_input(vec![tag("team", "storage"), tag("team", "platform")]);
    let (request, objects, notifier) = request(
        "PutObjectTagging",
        Method::PUT,
        "/bucket/reports?tagging",
        input,
        ScriptedObjects::default(),
    );

    let error = Adapter.put_object_tagging(request).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::InvalidTag);
    assert!(objects.asked().is_empty());
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn delete_tagging_on_an_unversioned_object_removes_the_tags_and_announces_it() {
    let input = DeleteObjectTaggingInput {
        bucket: "bucket".into(),
        key: "reports".into(),
        ..Default::default()
    };
    let objects = ScriptedObjects {
        object: Some(ObjectInfo::default()),
        ..Default::default()
    };
    let (request, objects, notifier) = request(
        "DeleteObjectTagging",
        Method::DELETE,
        "/bucket/reports?tagging",
        input,
        objects,
    );

    let output = Adapter.delete_object_tagging(request).await.unwrap().output;

    assert!(output.version_id.is_none());
    assert_eq!(
        objects.asked(),
        ["get_object_info bucket reports", "delete_object_tags bucket reports"]
    );
    assert_eq!(
        *notifier.calls.lock(),
        [format!("deliver_entry {}", event::OBJECT_CREATED_DELETE_TAGGING)]
    );
}

#[tokio::test]
async fn tagging_reads_report_missing_objects_missing_versions_and_quorum_failures() {
    let missing = ObjectNotFound { bucket: "bucket".into(), object: "reports".into(), ..Default::default() };
    let missing_version = VersionNotFound {
        bucket: "bucket".into(), object: "reports".into(), version_id: VERSION.into(), ..Default::default()
    };
    let outcomes: [(Error, Option<&str>, &str); 3] = [
        (missing.into(), None, "NoSuchKey"),
        (missing_version.into(), Some(VERSION), "NoSuchVersion"),
        (InsufficientReadQuorum::default().into(), None, "SlowDownRead"),
    ];
    for (failure, version, code) in outcomes {
        let uri = version.map_or_else(|| "/bucket/reports?tagging".to_owned(), |id| format!("/bucket/reports?tagging&versionId={id}"));
        let input = GetObjectTaggingInput {
            bucket: "bucket".into(), key: "reports".into(), version_id: version.map(str::to_owned), ..Default::default()
        };
        let objects = ScriptedObjects { tag_read_error: parking_lot::Mutex::new(Some(failure)), ..Default::default() };
        let (request, objects, _) = request("GetObjectTagging", Method::GET, &uri, input, objects);

        let error = Adapter.get_object_tagging(request).await.unwrap_err();

        assert_eq!(error.code().as_str(), code);
        assert_eq!(objects.asked(), ["get_object_tags bucket reports"]);
    }
}

#[tokio::test]
async fn an_invalid_tagging_version_is_rejected_before_fetching_the_tags() {
    let input = GetObjectTaggingInput {
        bucket: "bucket".into(), key: "reports".into(), version_id: Some("invalid".into()), ..Default::default()
    };
    let (request, objects, _) = request(
        "GetObjectTagging", Method::GET, "/bucket/reports?tagging&versionId=invalid", input, ScriptedObjects::default(),
    );

    assert_eq!(Adapter.get_object_tagging(request).await.unwrap_err().code(), &S3ErrorCode::InvalidArgument);
    assert!(objects.asked().is_empty());
}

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
