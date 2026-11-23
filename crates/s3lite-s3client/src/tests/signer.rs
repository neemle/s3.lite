//! Signature checks of the `s3_client` signer against the examples of the AWS documentation.
use s3lite_time::Timestamp;
use chrono::{DateTime, Utc};
use crate::signer::{EMPTY_SHA256, SignParams, SignRequest, sign_v4};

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
// https://docs.aws.amazon.com/AmazonS3/latest/API/sigv4-streaming.html (chunk signatures for the seed signature)
// SigV2 presign example of the AWS docs (GET /johnsmith/photos/puppy.jpg, Expires 1175139620).
