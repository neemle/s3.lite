use super::*;

#[test]
fn the_upload_id_names_the_deployment_that_started_it() {
    let id = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode("deployment-1.6f1a-uuid");
    assert_eq!(deployment_of(&id).as_deref(), Some("deployment-1"));
}

#[test]
fn an_upload_id_that_is_not_ours_names_no_deployment() {
    assert_eq!(deployment_of("not base64 at all!"), None);
    assert_eq!(deployment_of(&base64::engine::general_purpose::URL_SAFE_NO_PAD.encode("nodots")), None);
}

#[test]
fn hop_by_hop_headers_do_not_travel_back() {
    let mut headers = HeaderMap::new();
    headers.insert("connection", "close".parse().unwrap());
    headers.insert("content-length", "3".parse().unwrap());
    headers.insert("etag", "\"x\"".parse().unwrap());
    let kept = without_hop_headers(headers);
    assert!(kept.contains_key("etag") && !kept.contains_key("connection") && !kept.contains_key("content-length"));
}
