use super::*;

fn head_for(host: &str, with_length: bool) -> ReqHead {
    let mut headers = ::http::HeaderMap::new();
    headers.insert(::http::header::HOST, host.parse().unwrap());
    if with_length {
        headers.insert(::http::header::CONTENT_LENGTH, "3".parse().unwrap());
    }
    ReqHead::new(&::http::Method::PUT, &"/bucket/key?x=1".parse::<::http::Uri>().unwrap(), &headers, "10.0.0.1:1234", false)
}

fn endpoint_at(host: &str) -> ProxyEndpoint {
    ProxyEndpoint { endpoint: Endpoint { url: s3lite_urlkit::URL { host: host.into(), ..Default::default() }, ..Default::default() }, transport: None }
}

#[test]
fn a_proxied_request_goes_to_the_endpoint_with_the_host_it_was_addressed_to_and_the_length_of_its_body() {
    let body = Bytes::from_static(b"abc");
    let sent = proxy_http_request(&head_for("client.example", false), "http", &endpoint_at("node1:9000"), &body).unwrap();
    assert_eq!(sent.uri().to_string(), "http://node1:9000/bucket/key?x=1");
    assert_eq!(sent.headers().get(::http::header::HOST).unwrap(), "client.example", "the host of the client is passed on");
    assert_eq!(sent.headers().get(::http::header::CONTENT_LENGTH).unwrap(), "3");

    // a request addressed to the endpoint itself, with its length stated, is sent as it is
    let sent = proxy_http_request(&head_for("node1:9000", true), "https", &endpoint_at("node1:9000"), &body).unwrap();
    assert_eq!(sent.uri().scheme_str(), Some("https"));
    assert_eq!(sent.headers().get_all(::http::header::HOST).iter().count(), 1);
    assert_eq!(sent.headers().get_all(::http::header::CONTENT_LENGTH).iter().count(), 1);

    // no body: no length is added; an endpoint that is no host is no request
    assert!(proxy_http_request(&head_for("node1:9000", false), "http", &endpoint_at("node1:9000"), &Bytes::new()).unwrap().headers().get(::http::header::CONTENT_LENGTH).is_none());
    assert!(proxy_http_request(&head_for("node1:9000", false), "http", &endpoint_at("not a host"), &body).is_err());
}
