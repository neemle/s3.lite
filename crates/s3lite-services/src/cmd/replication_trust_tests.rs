//! The trust of replication requests: the markers a request carries, what is stripped from a request that has not earned
//! the trust, and which headers a signature has to cover.
use super::*;
use ::http::{HeaderMap, HeaderName, HeaderValue, Method, Uri};

fn headers_of(entries: &[(&str, &str)]) -> HeaderMap {
    let mut headers = HeaderMap::new();
    for (name, value) in entries {
        headers.append(HeaderName::from_bytes(name.as_bytes()).unwrap(), HeaderValue::from_str(value).unwrap());
    }
    headers
}

fn head_of(target: &str, headers: &[(&str, &str)]) -> ReqHead {
    let mut all = headers_of(headers);
    all.insert(::http::header::HOST, HeaderValue::from_static("127.0.0.1:9000"));
    ReqHead::new(&Method::PUT, &target.parse::<Uri>().unwrap(), &all, "10.0.0.1:1234", false)
}

const AUTHORIZATION: &str = "authorization";
const CREDENTIAL: &str = "AWS4-HMAC-SHA256 Credential=peer/20240102/us-east-1/s3/aws4_request, SignedHeaders=SIGNED, Signature=0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn authorization(signed: &str) -> String {
    CREDENTIAL.replace("SIGNED", signed)
}

#[test]
fn the_replication_marker_has_one_accepted_wire_value() {
    let marker = xhttp::SRV_SOURCE_REPLICATION_REQUEST;
    assert!(has_replication_marker(&headers_of(&[(marker, "true")])));
    for refused in ["True", "false", "1", "", "true "] {
        let headers = headers_of(&[(marker, refused)]);
        assert!(!has_replication_marker(&headers), "{refused:?} is not the marker");
        assert!(has_replication_marker_header(&headers), "the header is there all the same");
    }
    let twice = headers_of(&[(marker, "true"), (marker, "true")]);
    assert!(!has_replication_marker(&twice), "two values are not one marker");
    assert!(has_replication_marker_header(&twice));
    assert!(!has_replication_marker(&HeaderMap::new()));
    assert!(!has_replication_marker_header(&HeaderMap::new()));
}

#[test]
fn a_replica_declares_itself_with_the_replica_status_and_no_other_status() {
    let status = xhttp::AMZ_BUCKET_REPLICATION_STATUS;
    assert!(has_replica_status(&headers_of(&[(status, "REPLICA")])));
    for other in ["COMPLETED", "PENDING", "replica", ""] {
        assert!(!has_replica_status(&headers_of(&[(status, other)])), "{other:?}");
    }
    assert!(!has_replica_status(&HeaderMap::new()));
}

#[test]
fn the_trust_of_the_context_is_off_until_it_is_set_and_a_replica_needs_the_trust_of_the_marker() {
    let ctx = Ctx::background();
    assert!(!is_trusted_replication(&ctx) && !is_replica_trusted(&ctx));
    for (trusted, replica, expected) in [(true, true, (true, true)), (true, false, (true, false)), (false, true, (false, false)), (false, false, (false, false))] {
        let bound = with_replication_trust(&ctx, trusted, replica);
        assert_eq!((is_trusted_replication(&bound), is_replica_trusted(&bound)), expected, "trusted={trusted} replica={replica}");
    }
}

#[test]
fn a_request_without_the_trust_loses_every_internal_header_and_keeps_the_public_ones() {
    let internal: Vec<(&str, &str)> = REPLICATION_REQUEST_HEADERS.iter().map(|name| (*name, "x")).collect();
    let public = [("x-amz-meta-color", "blue"), ("content-type", "text/plain"), ("x-amz-server-side-encryption-customer-algorithm", "AES256")];
    let all: Vec<(&str, &str)> = internal.iter().chain(public.iter()).copied().collect();
    let head = head_of("/bucket/object", &all);
    assert!(has_replication_request_headers(&head.headers));

    let (ctx, stripped) = apply_replication_trust(&Ctx::background(), &head, false, true);
    assert!(!is_trusted_replication(&ctx) && !is_replica_trusted(&ctx), "a replica is trusted only together with the marker");
    assert!(!has_replication_request_headers(&stripped.headers), "{:?}", stripped.headers);
    for (name, value) in public {
        assert_eq!(stripped.headers.get(name).and_then(|value| value.to_str().ok()), Some(value), "{name} is not internal");
    }
    assert!(has_replication_request_headers(&head.headers), "the request itself is left as it was");

    let (ctx, kept) = apply_replication_trust(&Ctx::background(), &head, true, true);
    assert!(is_trusted_replication(&ctx) && is_replica_trusted(&ctx));
    assert_eq!(kept.headers, head.headers, "a trusted request keeps its headers");
}

#[test]
fn each_internal_header_alone_marks_a_request_as_carrying_replication_controls() {
    assert!(!has_replication_request_headers(&headers_of(&[("x-amz-meta-color", "blue")])));
    for name in REPLICATION_REQUEST_HEADERS.iter() {
        let mut headers = headers_of(&[(name, "x"), ("x-amz-meta-color", "blue")]);
        assert!(has_replication_request_headers(&headers), "{name}");
        strip_replication_request_headers(&mut headers);
        assert!(!has_replication_request_headers(&headers), "{name} is stripped");
        assert!(headers.contains_key("x-amz-meta-color"));
    }
}

#[test]
fn a_source_seal_makes_a_raw_ssec_replica_only_for_a_trusted_replica() {
    for name in SSEC_REPLICA_SEAL_HEADERS.iter() {
        let headers = headers_of(&[(name, "sealed")]);
        assert!(is_raw_ssec_replica(&headers, true), "{name}");
        assert!(!is_raw_ssec_replica(&headers, false), "{name} alone is client controlled");
        assert!(!is_raw_ssec_replica(&headers_of(&[(name, "")]), true), "an empty seal is no seal");
    }
    assert!(!is_raw_ssec_replica(&headers_of(&[("x-amz-meta-color", "blue")]), true));
    assert!(!is_raw_ssec_replica(&HeaderMap::new(), true));
}

#[test]
fn the_signature_has_to_cover_every_internal_header_the_request_carries() {
    let marker = xhttp::SRV_SOURCE_REPLICATION_REQUEST;
    let signed_marker = format!("host;{}", marker.to_lowercase());
    let covered = head_of("/bucket/object", &[(AUTHORIZATION, &authorization(&signed_marker)), (marker, "true")]);
    assert!(replication_headers_signed(&covered));

    let uncovered = head_of("/bucket/object", &[(AUTHORIZATION, &authorization("host")), (marker, "true")]);
    assert!(!replication_headers_signed(&uncovered), "the marker was added after the signature");

    let nothing_internal = head_of("/bucket/object", &[(AUTHORIZATION, &authorization("host"))]);
    assert!(replication_headers_signed(&nothing_internal), "no internal header, nothing to cover");

    let unsigned = head_of("/bucket/object", &[(marker, "true")]);
    assert!(!replication_headers_signed(&unsigned), "no authorization header");

    let presigned = head_of("/bucket/object?X-Amz-Credential=peer", &[(AUTHORIZATION, &authorization(&signed_marker)), (marker, "true")]);
    assert!(!replication_headers_signed(&presigned), "a query grant cannot confer the trust of a peer");

    let other_scheme = head_of("/bucket/object", &[(AUTHORIZATION, "AWS peer:c2lnbmF0dXJl"), (marker, "true")]);
    assert!(!replication_headers_signed(&other_scheme), "SigV2 cannot confer the trust of a peer");
}
