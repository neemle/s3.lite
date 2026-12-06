#[path = "../../../tests/vendor_fixture/mod.rs"]
mod vendor_fixture;
use crate::internal::http as x;
use crate::internal::http::alias_pairs;
use s3lite_kernel::domain::kernel::vendor::Vendor;

#[test]
fn headers_keep_their_values_when_neutral_spellings_are_absent() {
    use http::HeaderValue;

    let mut headers = http::HeaderMap::new();
    x::alias_request_headers(&mut headers);
    assert!(headers.is_empty());

    headers.insert(x::SRV_FORCE_CREATE.get(), HeaderValue::from_static("false"));
    headers.insert(x::SRV_FORCE_DELETE.get(), HeaderValue::from_static("true"));
    headers.insert(x::SRV_PEER_CALL.get(), HeaderValue::from_static("node-3"));
    x::alias_request_headers(&mut headers);
    assert_eq!(headers[x::SRV_FORCE_CREATE.get()], "false");
    assert_eq!(headers[x::SRV_FORCE_DELETE.get()], "true");
    assert_eq!(headers[x::SRV_PEER_CALL.get()], "node-3");
    assert_eq!(headers.len(), 3, "in the default profile the neutral spelling is the vendor's own: nothing is added");
}

fn name(text: &str) -> http::HeaderName {
    http::HeaderName::from_bytes(text.as_bytes()).unwrap()
}

#[test]
fn a_vendor_of_another_name_gets_the_neutral_values_under_its_own_names() {
    use http::HeaderValue;

    let neutral = Vendor::default();
    let compat = vendor_fixture::compat_vendor();
    let pairs = [(x::SRV_FORCE_DELETE.build(&neutral), x::SRV_FORCE_DELETE.build(&compat)), (x::SRV_FORCE_CREATE.build(&neutral), x::SRV_FORCE_CREATE.build(&compat))];
    let run = |headers: &mut http::HeaderMap| alias_pairs(headers, pairs.iter().map(|(from, to)| (from.as_str(), to.as_str())));

    let mut headers = http::HeaderMap::new();
    run(&mut headers);
    assert!(headers.is_empty(), "an absent header stays absent");

    headers.insert(name(&pairs[1].1), HeaderValue::from_static("false"));
    headers.insert(name(&pairs[0].0), HeaderValue::from_static("true"));
    headers.insert(name(&pairs[0].1), HeaderValue::from_static("false"));
    run(&mut headers);
    assert_eq!(headers[pairs[0].1.as_str()], "true", "the neutral spelling wins when both are sent");
    assert_eq!(headers[pairs[0].0.as_str()], "true", "the neutral header stays: a signed request lists it");
    assert_eq!(headers[pairs[1].1.as_str()], "false", "a header that comes in the vendor's spelling only is kept");
    assert_eq!(vendor_fixture::expect("ident.http.SRV_FORCE_DELETE"), pairs[0].1);
}
