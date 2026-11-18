//! Signature checks of the `s3_client` signer against the examples of the AWS documentation.
use s3lite_time::Timestamp;
use chrono::{DateTime, Utc};
use s3lite_s3client::signer::*;

const AK: &str = "AKIAIOSFODNN7EXAMPLE";
const SK: &str = "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY";

fn t() -> Timestamp {
    DateTime::parse_from_rfc3339("2013-05-24T00:00:00Z").unwrap().with_timezone(&Utc).into()
}

// https://docs.aws.amazon.com/AmazonS3/latest/API/sig-v4-header-based-auth.html (GET Object)
#[test]
fn sigv4_header_get_object() {
    let mut request = SignRequest {
        method: "GET".into(),
        host: "examplebucket.s3.amazonaws.com".into(),
        path: "/test.txt".into(),
        query: vec![],
        headers: vec![("Range".into(), "bytes=0-9".into()), ("X-Amz-Content-Sha256".into(), EMPTY_SHA256.into())],
    };
    sign_v4(&mut request, &SignParams::new(AK, SK, "", "us-east-1"), EMPTY_SHA256, t());
    let auth = request.header("Authorization").unwrap();
    assert!(auth.ends_with("Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"), "{}", auth);
    assert!(auth.contains("SignedHeaders=host;range;x-amz-content-sha256;x-amz-date"), "{}", auth);
}

// https://docs.aws.amazon.com/AmazonS3/latest/API/sigv4-query-string-auth.html
#[test]
fn sigv4_presigned_get_object() {
    let request = SignRequest { method: "GET".into(), host: "examplebucket.s3.amazonaws.com".into(), path: "/test.txt".into(), query: vec![], headers: vec![] };
    let q = pre_sign_v4(&request, &SignParams::new(AK, SK, "", "us-east-1"), 86400, t());
    let signal = &q.iter().find(|(k, _)| k == "X-Amz-Signature").unwrap().1;
    assert_eq!(signal, "aeeed9bbccd4d02ee5c0109b86d86835f995330da4c265957d157751f604d404");
}

// https://docs.aws.amazon.com/AmazonS3/latest/API/sigv4-streaming.html (chunk signatures for the seed signature)
#[test]
fn sigv4_streaming_chunks() {
    let seed = "4f232c4386841ef735655705268965c44a0e4690baa4adea153f7db9fa80a0a9";
    let mut c = StreamingChunker::new(SK, "us-east-1", t(), seed);
    let sig_of = |framed: &[u8]| -> String {
        let line = std::str::from_utf8(&framed[..framed.iter().position(|b| *b == b'\r').unwrap()]).unwrap().to_string();
        line.split("chunk-signature=").nth(1).unwrap().to_string()
    };
    let c1 = c.chunk(&vec![b'a'; 65536]);
    assert_eq!(sig_of(&c1), "ad80c730a21e5b8d04586a2213dd63b9a0e99e0e2307b0ade35a65485a288648");
    let c2 = c.chunk(&vec![b'a'; 1024]);
    assert_eq!(sig_of(&c2), "0055627c9e194cb4542bae2aa5492e3c1575bbb81b612b7d234b86a503ef5497");
    let c3 = c.chunk(&[]);
    assert_eq!(sig_of(&c3), "b6c6ea8a5354eaf15b3cb7646744f4275b71ea724fed81ceb9323e279d449df9");
    // Content-Length of the doc example: 66824 for 66560 bytes of data.
    assert_eq!(streaming_size(66560, 65536), 66824);
}

// SigV2 presign example of the AWS docs (GET /johnsmith/photos/puppy.jpg, Expires 1175139620).
#[test]
fn sigv2_presign() {
    let request = SignRequest { method: "GET".into(), host: "s3.amazonaws.com".into(), path: "/johnsmith/photos/puppy.jpg".into(), query: vec![], headers: vec![] };
    let q = pre_sign_v2(&request, "/johnsmith/photos/puppy.jpg", "AKIAIOSFODNN7EXAMPLE", "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY", 1175139620);
    let signal = &q.iter().find(|(k, _)| k == "Signature").unwrap().1;
    assert_eq!(signal, "NpgCjnDzrM+WFzoENXmpNDUsSn8=");
}
