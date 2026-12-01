use super::*;
use crate::doubles_tests::{ScriptedObjects, headers, request};
use crate::errors::from_code;

const XML: &[u8] = b"<CORSConfiguration><CORSRule><AllowedOrigin>https://app.example</AllowedOrigin><AllowedMethod>GET</AllowedMethod></CORSRule></CORSConfiguration>";

fn check(pairs: &[(&str, &str)], xml: Option<&[u8]>) -> S3Result<()> {
    let (mut request, _) = request("PutBucketCors", ("bucket", ""), http::Method::PUT, "/bucket?cors", headers(pairs), (), ScriptedObjects::default());
    if let Some(xml) = xml {
        request.extensions.insert(RawBody(Bytes::copy_from_slice(xml)));
    }
    require(&Cx::of(&request), &request)
}

#[test]
fn plain_configuration_requires_a_digest_header() {
    let error = check(&[], Some(XML)).expect_err("a digest must accompany the XML");
    assert_eq!(error.code(), from_code(ERR_MISSING_CONTENT_MD5).code());

    let error = check(&[("content-md5", "!")], Some(XML)).expect_err("a digest must be base64");
    assert_eq!(error.code(), from_code(ERR_MISSING_CONTENT_MD5).code());
}

#[test]
fn md5_is_checked_against_the_wire_bytes() {
    let md5 = base64::engine::general_purpose::STANDARD.encode(Md5::digest(XML));
    let headers = [("content-md5", md5.as_str())];
    check(&headers, Some(XML)).unwrap();

    let reformatted = [b"\n".as_slice(), XML].concat();
    let error = check(&headers, Some(&reformatted)).expect_err("changes in whitespace also affect the wire digest");
    assert_eq!(error.code(), &s3s::S3ErrorCode::BadDigest);
}

#[test]
fn full_object_sha256_can_be_used_in_place_of_md5() {
    let sha256 = base64::engine::general_purpose::STANDARD.encode(sha2::Sha256::digest(XML));
    check(&[("x-amz-checksum-sha256", &sha256)], Some(XML)).unwrap();

    let wrong = base64::engine::general_purpose::STANDARD.encode(sha2::Sha256::digest(b"other XML"));
    let error = check(&[("x-amz-checksum-sha256", &wrong)], Some(XML)).expect_err("the SHA256 also has to match");
    assert_eq!(error.code(), &s3s::S3ErrorCode::BadDigest);
}

#[test]
fn a_checksum_trailer_is_recognized_before_the_payload_is_parsed() {
    let headers = [
        ("x-amz-trailer", "x-amz-checksum-crc32"),
        ("x-amz-content-sha256", "STREAMING-UNSIGNED-PAYLOAD-TRAILER"),
        ("content-encoding", "aws-chunked"),
    ];
    check(&headers, None).unwrap();
}
