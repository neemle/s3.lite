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
