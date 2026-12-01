use super::*;
use crate::ctx::Prepared;
use crate::doubles_tests::{
    ScriptMetadata, ScriptNotifier, ScriptPolicy, ScriptedObjects, request, request_with_notifier,
};
use crate::{front, stack};
use axum::body::Body;
use http::{HeaderMap, Method, StatusCode};
use s3lite_ports::{cmd::engine_vocab::RestoreRequestStatus, ports::locking::RWLocker};
use s3lite_services::internal::bucket::lifecycle::TRANSITION_COMPLETE;
use s3lite_types::cmd::{InsufficientReadQuorum, InvalidObjectState, MethodNotAllowed, new_restore_attempt};
use s3s::S3ErrorCode;
use std::time::Duration;
use tower::ServiceExt;

#[tokio::test]
async fn negative_restore_days_are_rejected_before_changing_the_restore_expiry() {
    const URI: &str = "/records/archive?restore";
    const XML: &str = "<RestoreRequest><Days>-1</Days></RestoreRequest>";
    let mut object = ObjectInfo::default();
    object.transitioned_object.status = TRANSITION_COMPLETE.into();
    let (setup, objects) = request(
        "RestoreObject",
        ("records", "archive"),
        Method::POST,
        URI,
        HeaderMap::new(),
        (),
        ScriptedObjects { object: Some(object), ..Default::default() },
    );
    let state = Prepared::of(&setup.extensions).state;
    let request = http::Request::post(URI)
        .header("host", "s3.example")
        .header("content-type", "application/xml")
        .header("content-length", XML.len())
        .body(Body::from(XML))
        .unwrap();

    let response = stack::build(state, front::service(state)).oneshot(request).await.unwrap();
    let status = response.status();
    let body = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();
    let xml = std::str::from_utf8(&body).unwrap();

    assert_eq!(status, StatusCode::BAD_REQUEST, "{xml}");
    assert!(xml.contains("<Code>MalformedXML</Code>"), "{xml}");
    assert!(xml.contains("restoration days should be at least 1"), "{xml}");
    assert_eq!(objects.asked(), ["get_object_info records archive"]);
}

#[tokio::test]
async fn starting_a_native_restore_replies_accepted_and_transfers_the_lock_to_the_worker() {
    let input = RestoreObjectInput { bucket: "records".into(), key: "archive".into(), ..Default::default() };
    let (request, objects, _, notifier) = request_with_notifier(
        "RestoreObject", ("records", "archive"), Method::POST, "/records/archive?restore", HeaderMap::new(), input,
        ScriptedObjects::default(), ScriptPolicy::default(), ScriptMetadata::default(), ScriptNotifier::default(),
    );
    let context = Cx::of(&request);
    let lock = objects.locker.get_lock(&context.ctx, &context.state.infra.operation_timeout).await.unwrap();
    let cancel = lock.context().child();
    let owner = Arc::new(RestoreOwner::new(objects.locker.clone(), lock, cancel.clone(), cancel.clone()));
    let mut info = ObjectInfo { bucket: "records".into(), name: "archive".into(), size: 14, ..Default::default() };
    info.transitioned_object.status = TRANSITION_COMPLETE.into();
    let started = Started { attempt: new_restore_attempt(&info), info: info.clone(), owner, date: utc_now().to_rfc3339_nano() };
    let restore = Arc::new(RestoreObjectRequest { days: 2, ..Default::default() });
    let expiry = lifecycle::expected_expiry_time(utc_now(), 2);

    let response = launch(
        context,
        &request.input,
        (restore, ObjectOptions::default(), info, expiry),
        RestoreMode::Native(started),
    ).await;

    tokio::time::timeout(Duration::from_secs(1), cancel.cancelled()).await.unwrap();
    assert_eq!(response.status, Some(StatusCode::ACCEPTED));
    assert_eq!(objects.asked(), ["restore_transitioned_object records archive"]);
    assert_eq!(*objects.locker.calls.lock(), ["get_lock", "unlock_exclusive"]);
    assert_eq!(*notifier.calls.lock(), [
        format!("deliver_entry {}", event::OBJECT_RESTORE_POST),
        format!("deliver_entry {}", event::OBJECT_RESTORE_COMPLETED),
    ]);
}

#[tokio::test]
async fn renewing_an_existing_restore_updates_its_expiry_without_starting_a_worker() {
    const URI: &str = "/records/archive?restore";
    const XML: &str = "<RestoreRequest><Days>3</Days></RestoreRequest>";
    let mut restored = ObjectInfo { bucket: "records".into(), name: "archive".into(), ..Default::default() };
    restored.transitioned_object.status = TRANSITION_COMPLETE.into();
    let (setup, objects, _, notifier) = request_with_notifier(
        "RestoreObject", ("records", "archive"), Method::POST, URI, HeaderMap::new(), (),
        ScriptedObjects { object: Some(restored.clone()), written: restored, ..Default::default() },
        ScriptPolicy::default(), ScriptMetadata::default(), ScriptNotifier::default(),
    );
    let state = Prepared::of(&setup.extensions).state;
    let request = http::Request::post(URI)
        .header("host", "s3.example")
        .header("content-type", "application/xml")
        .header("content-length", XML.len())
        .body(Body::from(XML)).unwrap();

    let response = stack::build(state, front::service(state)).oneshot(request).await.unwrap();

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(objects.asked(), ["get_object_info records archive", "restore_request archive"]);
    assert!(notifier.calls.lock().is_empty());
}

fn archived_object() -> ObjectInfo {
    let mut info = ObjectInfo { bucket: "records".into(), name: "archive".into(), size: 14, ..Default::default() };
    info.transitioned_object.status = TRANSITION_COMPLETE.into();
    info
}

fn native_request(
    uri: &str, days: Option<i32>, script: ScriptedObjects,
) -> (S3Request<RestoreObjectInput>, Arc<ScriptedObjects>, Arc<ScriptNotifier>) {
    let input = RestoreObjectInput {
        bucket: "records".into(),
        key: "archive".into(),
        restore_request: days.map(|days| RestoreRequest { days: Some(days), ..Default::default() }),
        ..Default::default()
    };
    let (request, objects, _, notifier) = request_with_notifier(
        "RestoreObject", ("records", "archive"), Method::POST, uri, HeaderMap::new(), input,
        script, ScriptPolicy::default(), ScriptMetadata::default(), ScriptNotifier::default(),
    );
    (request, objects, notifier)
}

#[tokio::test]
async fn restore_without_a_lock_owner_returns_an_error_before_starting() {
    let archived = archived_object();
    let registration = RestoreRequestStatus {
        attempt: Some(new_restore_attempt(&archived)),
        obj_info: archived.clone(),
        ..Default::default()
    };
    let (request, objects, notifier) = native_request(
        "/records/archive?restore",
        Some(2),
        ScriptedObjects {
            object: Some(archived),
            restore_registration: parking_lot::Mutex::new(Some(Ok(registration))),
            ..Default::default()
        },
    );

    let error = restore_object(request).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::InternalError);
    assert_eq!(error.status_code(), Some(StatusCode::INTERNAL_SERVER_ERROR));
    assert_eq!(objects.asked(), ["get_object_info records archive", "restore_request archive"]);
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn missing_restore_body_and_invalid_version_are_rejected_before_reading_the_object() {
    let (request, objects, _) = native_request("/records/archive?restore", None, ScriptedObjects::default());
    let error = restore_object(request).await.unwrap_err();
    assert_eq!(error.code().as_str(), "EmptyRequestBody");
    assert!(objects.asked().is_empty());

    let (request, objects, _) = native_request(
        "/records/archive?restore&versionId=invalid", Some(2), ScriptedObjects::default(),
    );
    let error = restore_object(request).await.unwrap_err();
    assert_eq!(error.code(), &S3ErrorCode::InvalidArgument);
    assert_eq!(error.message(), Some("Invalid version id specified"));
    assert!(objects.asked().is_empty());
}

#[tokio::test]
async fn a_missing_object_or_one_still_in_the_bucket_cannot_be_restored() {
    for (object, code) in [(None, S3ErrorCode::NoSuchKey), (Some(ObjectInfo::default()), S3ErrorCode::InvalidObjectState)] {
        let (request, objects, notifier) = native_request(
            "/records/archive?restore", Some(2), ScriptedObjects { object, ..Default::default() },
        );
        assert_eq!(restore_object(request).await.unwrap_err().code(), &code);
        assert_eq!(objects.asked(), ["get_object_info records archive"]);
        assert!(notifier.calls.lock().is_empty());
    }
}

#[tokio::test]
async fn zero_restore_days_cannot_register_an_attempt() {
    let (request, objects, _) = native_request(
        "/records/archive?restore", Some(0), ScriptedObjects { object: Some(archived_object()), ..Default::default() },
    );

    let error = restore_object(request).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::MalformedXML);
    assert_eq!(error.message(), Some("restoration days should be at least 1"));
    assert_eq!(objects.asked(), ["get_object_info records archive"]);
}

#[tokio::test]
async fn registration_reports_an_ongoing_restore_a_changed_object_or_a_read_quorum_failure() {
    let failures: [(Error, &str); 4] = [
        (RestoreError::RestoreInProgress.into(), "RestoreAlreadyInProgress"),
        (InvalidObjectState::default().into(), "InvalidObjectState"),
        (MethodNotAllowed::default().into(), "InvalidObjectState"),
        (InsufficientReadQuorum::default().into(), "SlowDownRead"),
    ];
    for (failure, code) in failures {
        let script = ScriptedObjects {
            object: Some(archived_object()),
            restore_registration: parking_lot::Mutex::new(Some(Err(failure))),
            ..Default::default()
        };
        let (request, objects, notifier) = native_request("/records/archive?restore", Some(2), script);

        assert_eq!(restore_object(request).await.unwrap_err().code().as_str(), code);
        assert_eq!(objects.asked(), ["get_object_info records archive", "restore_request archive"]);
        assert!(notifier.calls.lock().is_empty());
    }
}

#[tokio::test]
async fn a_disconnected_peer_prevents_native_restore_registration() {
    use s3lite_kernel::domain::kernel::net::parse_host;
    use s3lite_services::cmd::{NotificationSys, new_peer_rest_client, rpc_host_of};

    let (request, objects, notifier) = native_request(
        "/records/archive?restore", Some(2), ScriptedObjects { object: Some(archived_object()), ..Default::default() },
    );
    let state = Prepared::of(&request.extensions).state;
    let host = parse_host("replica.example.invalid:9000").unwrap();
    let peer = Arc::new(new_peer_rest_client(&host, "http://replica.example.invalid:9000", rpc_host_of(state)));
    let notifications = NotificationSys::new(vec![peer.clone()], vec![None, Some(peer)], state);
    state.notify.notification_sys.svc_set(Some(Arc::new(notifications)));

    let error = restore_object(request).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::ServiceUnavailable);
    assert!(error.message().unwrap().contains("replica.example.invalid:9000"));
    assert_eq!(objects.asked(), ["get_object_info records archive"]);
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn a_failed_restore_worker_uses_the_registered_attempt_and_unlocks_without_emitting_completion() {
    let info = archived_object();
    let (request, objects, notifier) = native_request(
        "/records/archive?restore", Some(2),
        ScriptedObjects {
            object: Some(info.clone()),
            restore_failure: parking_lot::Mutex::new(Some(RestoreError::RestoreSuperseded.into())),
            ..Default::default()
        },
    );
    let context = Cx::of(&request);
    let lock = objects.locker.get_lock(&context.ctx, &context.state.infra.operation_timeout).await.unwrap();
    let cancel = lock.context().child();
    let owner = Arc::new(RestoreOwner::new(objects.locker.clone(), lock, cancel.clone(), cancel.clone()));
    let attempt = new_restore_attempt(&info);
    let date = "Mon, 30 Nov 2026 14:00:00 GMT";
    *objects.restore_registration.lock() = Some(Ok(RestoreRequestStatus {
        obj_info: info, attempt: Some(attempt.clone()), owner: Some(owner.clone()), date: date.into(),
    }));

    let response = restore_object(request).await.unwrap();
    tokio::time::timeout(Duration::from_secs(1), cancel.cancelled()).await.unwrap();

    assert_eq!(response.status, Some(StatusCode::ACCEPTED));
    assert_eq!(objects.asked(), [
        "get_object_info records archive", "restore_request archive", "restore_transitioned_object records archive",
    ]);
    assert_eq!(*objects.locker.calls.lock(), ["get_lock", "unlock_exclusive"]);
    assert_eq!(*notifier.calls.lock(), [format!("deliver_entry {}", event::OBJECT_RESTORE_POST)]);
    let restores = objects.restore_options.lock();
    let [options] = restores.as_slice() else { panic!("expected one restore attempt") };
    assert_eq!(options.version_id, attempt.version_id);
    assert_eq!(options.transition.attempt.as_ref().unwrap().id, attempt.id);
    assert_eq!(options.transition.restore_date, date);
    assert!(Arc::ptr_eq(options.transition.owner.as_ref().unwrap(), &owner));
}
