use super::{Method, StatusCode, remove_document};

#[test]
fn elasticsearch_does_not_acknowledge_a_delete_when_the_existence_check_fails() {
    for failed in [StatusCode::FORBIDDEN, StatusCode::SERVICE_UNAVAILABLE] {
        let document = "/archived-objects/_doc/key";
        let mut requests = Vec::new();

        let error = remove_document(document, |method, path| {
            assert_eq!(path, document);
            requests.push(method);
            Ok(failed)
        }).unwrap_err();

        assert!(error.to_string().contains(failed.as_str()));
        assert_eq!(requests, [Method::HEAD]);
    }
}

#[test]
fn elasticsearch_delete_accepts_a_document_that_disappeared_after_the_probe() {
    let document = "/archived-objects/_doc/key";
    let mut expected = [
        (Method::HEAD, StatusCode::OK),
        (Method::DELETE, StatusCode::NOT_FOUND),
    ].into_iter();

    remove_document(document, |method, path| {
        let (next_method, response) = expected.next().unwrap();
        assert_eq!(method, next_method);
        assert_eq!(path, document);
        Ok(response)
    }).unwrap();

    assert!(expected.next().is_none());
}

#[test]
fn elasticsearch_skips_a_missing_document_and_removes_an_existing_one() {
    let document = "/archived-objects/_doc/key";
    remove_document(document, |method, _| {
        assert_eq!(method, Method::HEAD);
        Ok(StatusCode::NOT_FOUND)
    }).unwrap();

    let mut requests = Vec::new();
    remove_document(document, |method, path| {
        assert_eq!(path, document);
        requests.push(method);
        Ok(StatusCode::OK)
    }).unwrap();
    assert_eq!(requests, [Method::HEAD, Method::DELETE]);
}

#[test]
fn elasticsearch_document_request_includes_basic_auth_and_the_event_record() {
    use super::super::es_document::new_client_v7;
    use crate::internal::event;
    use crate::pkg::net::parse_httpurl;
    use std::time::Duration;

    let client = new_client_v7(&super::ElasticsearchArgs {
        url: parse_httpurl("https://search.example:9200/").unwrap(),
        username: "archive".into(),
        password: "pass".into(),
        ..Default::default()
    });
    let mut entry = event::Event { event_name: event::OBJECT_CREATED_PUT, ..Default::default() };
    entry.s3.bucket.name = "archive".into();
    entry.s3.object.key = "daily.json".into();

    let request = client.document_request(
        Method::PUT, "/archive/_doc/record", Duration::from_secs(7), entry,
    ).build().unwrap();

    assert_eq!(request.method(), Method::PUT);
    assert_eq!(request.url().as_str(), "https://search.example:9200/archive/_doc/record");
    assert_eq!(request.timeout(), Some(&Duration::from_secs(7)));
    assert_eq!(request.headers()[reqwest::header::AUTHORIZATION], "Basic YXJjaGl2ZTpwYXNz");
    assert_eq!(request.headers()[reqwest::header::CONTENT_TYPE], "application/json");
    let bytes = request.body().and_then(reqwest::Body::as_bytes).unwrap();
    assert_eq!(bytes.last(), Some(&b'\n'));
    let body: serde_json::Value = serde_json::from_slice(bytes).unwrap();
    assert_eq!(body["Records"][0]["s3"]["object"]["key"], "daily.json");
}

// The existence probe can fail on its own: the server is gone and the request never answered. The delete is not
// attempted, and the failure of the transport - not the "document is gone" answer - is what the caller learns.
#[test]
fn elasticsearch_delete_reports_an_existence_probe_the_transport_refuses() {
    let error = remove_document("/archived-objects/_doc/key", |method, path| {
        assert_eq!(method, Method::HEAD);
        assert_eq!(path, "/archived-objects/_doc/key");
        Err(anyhow::anyhow!("connection reset by peer"))
    }).unwrap_err();

    assert_eq!(error.to_string(), "connection reset by peer");
}

// The same for the removal itself: the document was there when it was probed and the delete never went out, so
// the answer of the transport is reported instead of the accepted "already gone".
#[test]
fn elasticsearch_delete_reports_a_removal_the_transport_refuses() {
    let mut expected = [Method::HEAD, Method::DELETE].into_iter();

    let error = remove_document("/archived-objects/_doc/key", |method, _| {
        let next = expected.next().unwrap();
        assert_eq!(method, next);
        if method == Method::HEAD { Ok(StatusCode::OK) } else { Err(anyhow::anyhow!("connection reset by peer")) }
    }).unwrap_err();

    assert_eq!(error.to_string(), "connection reset by peer");
    assert!(expected.next().is_none(), "the delete was attempted before its failure was reported");
}
