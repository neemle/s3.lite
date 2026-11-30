use super::*;
use crate::ctx::Prepared;
use crate::doubles_tests::{
    ScriptMetadata, ScriptNotifier, ScriptPolicy, ScriptedObjects, request, request_with_notifier,
};
use crate::{front, stack};
use axum::body::Body;
use http::{HeaderMap, Method, StatusCode};
use s3lite_ports::ports::locking::RWLocker;
use s3lite_services::internal::bucket::lifecycle::TRANSITION_COMPLETE;
use s3lite_types::cmd::new_restore_attempt;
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
    let started = Started { attempt: new_restore_attempt(&info), info: info.clone(), owner: Some(owner), date: utc_now().to_rfc3339_nano() };
    let restore = Arc::new(RestoreObjectRequest { days: 2, ..Default::default() });
    let expiry = lifecycle::expected_expiry_time(utc_now(), 2);

    let response = launch(context, &request.input, (restore, ObjectOptions::default(), info, expiry), Some(started)).await.unwrap();

    tokio::time::timeout(Duration::from_secs(1), cancel.cancelled()).await.unwrap();
    assert_eq!(response.status, Some(StatusCode::ACCEPTED));
    assert_eq!(objects.asked(), ["restore_transitioned_object records archive"]);
    assert_eq!(*objects.locker.calls.lock(), ["get_lock", "unlock_exclusive"]);
    assert_eq!(*notifier.calls.lock(), [
        format!("deliver_entry {}", event::OBJECT_RESTORE_POST),
        format!("deliver_entry {}", event::OBJECT_RESTORE_COMPLETED),
    ]);
}
