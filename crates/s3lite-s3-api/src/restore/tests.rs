use crate::ctx::Prepared;
use crate::doubles_tests::{ScriptedObjects, request};
use crate::{front, stack};
use axum::body::Body;
use http::{HeaderMap, Method, StatusCode};
use s3lite_services::internal::bucket::lifecycle::TRANSITION_COMPLETE;
use s3lite_types::cmd::ObjectInfo;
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
