//! Trailing checksums (the value arrives after the body), transferring checksum headers, and the shared reader handles.
use crate::common::{
    ABC_SHA256, DIGITS, DIGITS_CRC32C_B64, DIGITS_CRC32_B64, DIGITS_MD5, EMPTY_SHA256, cause, ctx,
    headers, read_all, src,
};
use s3lite_hash::internal::hash::{
    CHECKSUM_CRC32, CHECKSUM_TRAILING, ChecksumMismatch, InvalidChecksumError, Options, Reader,
    ReaderPtr, add_checksum_header, checksum, create_reader, new_reader, sha256,
    transfer_checksum_header,
};
use std::collections::HashMap;
use base64::Engine as _;
use s3lite_testkit::catch_panic;
use std::sync::{Arc, Mutex};

type Trailer = Arc<Mutex<http::HeaderMap>>;

fn reader(data: &[u8]) -> Reader {
    new_reader(&ctx(), src(data), Options { size: data.len() as i64, actual_size: data.len() as i64, ..Default::default() }).unwrap()
}

fn announce(name: &str) -> http::HeaderMap {
    headers(&[("x-amz-trailer", name)])
}

fn trailer_with(pairs: &[(&str, &str)]) -> Trailer {
    Arc::new(Mutex::new(headers(pairs)))
}

#[test]
fn a_trailing_checksum_is_verified_against_the_trailer_that_arrives_with_the_body() {
    let test_reader = reader(DIGITS);
    let trailer = trailer_with(&[]);
    test_reader.add_checksum(&announce("x-amz-checksum-crc32"), Some(trailer.clone()), false).unwrap();
    assert_eq!(test_reader.content_crc_type(), CHECKSUM_CRC32 | CHECKSUM_TRAILING);
    assert_eq!(test_reader.content_crc().unwrap()["CRC32"], "", "no trailer yet");
    assert!(test_reader.checksum().is_some_and(|checksum| checksum.type_.trailing()));

    // the chunked body reader fills the shared map while the body is consumed
    trailer.lock().unwrap().insert("x-amz-checksum-crc32", http::HeaderValue::from_static(DIGITS_CRC32_B64));
    assert_eq!(read_all(&mut &test_reader).unwrap(), DIGITS);
    assert_eq!(test_reader.content_crc().unwrap()["CRC32"], DIGITS_CRC32_B64);
}

#[test]
fn a_wrong_or_unreadable_trailer_value_fails_the_read() {
    let test_reader = reader(DIGITS);
    let trailer = trailer_with(&[("x-amz-checksum-crc32", "AAAAAA==")]);
    test_reader.add_checksum(&announce("x-amz-checksum-crc32"), Some(trailer), false).unwrap();
    let error = read_all(&mut &test_reader).expect_err("the trailer carries another CRC");
    let mismatch = cause::<ChecksumMismatch>(&error).expect("ChecksumMismatch");
    assert_eq!((mismatch.algorithm.as_str(), mismatch.want.as_str(), mismatch.got.as_str()), ("CRC32", "AAAAAA==", DIGITS_CRC32_B64));

    let test_reader = reader(DIGITS);
    let trailer = trailer_with(&[("x-amz-checksum-crc32", "%%%")]);
    test_reader.add_checksum(&announce("x-amz-checksum-crc32"), Some(trailer), false).unwrap();
    let error = read_all(&mut &test_reader).expect_err("not base64");
    let mismatch = cause::<ChecksumMismatch>(&error).expect("ChecksumMismatch");
    assert_eq!((mismatch.want.as_str(), mismatch.got.as_str()), ("", "%%%"));
}

#[test]
fn add_checksum_without_a_trailer_behaves_like_the_header_form() {
    let test_reader = reader(DIGITS);
    test_reader.add_checksum(&headers(&[("x-amz-checksum-crc32", DIGITS_CRC32_B64)]), None, false).unwrap();
    assert_eq!(read_all(&mut &test_reader).unwrap(), DIGITS);
    assert_eq!(test_reader.content_crc().unwrap()["CRC32"], DIGITS_CRC32_B64);

    let test_reader = reader(DIGITS);
    test_reader.add_checksum(&http::HeaderMap::new(), None, false).unwrap();
    assert!(test_reader.checksum().is_none() && test_reader.content_crc().is_none());

    let test_reader = reader(DIGITS);
    let error = test_reader.add_checksum(&headers(&[("x-amz-checksum-nope", "x")]), None, false).unwrap_err();
    assert!(s3lite_errkit::find::<_, InvalidChecksumError>(&error).is_some());

    let test_reader = reader(DIGITS);
    test_reader.add_checksum(&headers(&[("x-amz-checksum-crc32", "AAAAAA==")]), None, true).unwrap();
    assert_eq!(read_all(&mut &test_reader).unwrap(), DIGITS, "ignore_value transfers without verifying");
    assert_eq!(test_reader.checksum().unwrap().encoded, "AAAAAA==");
}

#[test]
fn a_reader_built_from_a_cancellation_token_is_the_same_reader() {
    let options = Options { md5_hex: DIGITS_MD5.to_string(), size: 9, actual_size: 9, ..Default::default() };
    let reader = create_reader(ctx().to_token(), src(DIGITS), &options).unwrap();
    assert_eq!(read_all(&mut &reader).unwrap(), DIGITS);
    assert_eq!(reader.e_tag().string(), DIGITS_MD5);
    let bad = Options { md5_hex: "zz".to_string(), ..options };
    assert!(create_reader(ctx().to_token(), src(DIGITS), &bad).is_err());
}

#[test]
fn transferred_checksum_headers_follow_the_request() {
    let mut out = http::HeaderMap::new();
    transfer_checksum_header(&mut out, &headers(&[("x-amz-checksum-crc32", DIGITS_CRC32_B64)]), None);
    assert_eq!(out["x-amz-checksum-crc32"], DIGITS_CRC32_B64);

    // a trailing checksum is transferred with the value of the trailer, once there is one
    let mut out = http::HeaderMap::new();
    let source = announce("x-amz-checksum-crc32c");
    transfer_checksum_header(&mut out, &source, None);
    transfer_checksum_header(&mut out, &source, Some(&headers(&[])));
    assert!(out.is_empty(), "no trailer or an empty one: nothing to transfer");
    transfer_checksum_header(&mut out, &source, Some(&headers(&[("x-amz-checksum-crc32c", DIGITS_CRC32C_B64)])));
    assert_eq!(out["x-amz-checksum-crc32c"], DIGITS_CRC32C_B64);

    // invalid or absent checksums transfer nothing
    let mut out = http::HeaderMap::new();
    transfer_checksum_header(&mut out, &headers(&[("x-amz-checksum-nope", "x")]), None);
    transfer_checksum_header(&mut out, &http::HeaderMap::new(), None);
    assert!(out.is_empty());
}

#[test]
fn stored_checksums_become_response_headers() {
    use std::collections::HashMap;
    let stored: HashMap<String, String> = HashMap::from([
        ("CRC32".to_string(), DIGITS_CRC32_B64.to_string()),
        ("CRC32C".to_string(), "AAAA".to_string()),
        ("MD5".to_string(), DIGITS_CRC32_B64.to_string()),
        ("x-amz-checksum-type".to_string(), "FULL_OBJECT".to_string()),
    ]);
    let mut out = http::HeaderMap::new();
    add_checksum_header(&mut out, &stored);
    assert_eq!(out["x-amz-checksum-crc32"], DIGITS_CRC32_B64);
    assert_eq!(out["x-amz-checksum-type"], "FULL_OBJECT");
    assert_eq!(out.len(), 2, "a value that does not fit the algorithm and an unknown algorithm are left out");

    let unprintable = HashMap::from([("x-amz-checksum-type".to_string(), "bad\nvalue".to_string())]);
    let mut out = http::HeaderMap::new();
    add_checksum_header(&mut out, &unprintable);
    assert!(out.is_empty(), "a value that is no header value is not set");
}

#[tokio::test]
async fn a_shared_reader_is_read_through_every_handle() {
    let handle = Some(Arc::new(reader(DIGITS)));
    assert_eq!((handle.size(), handle.actual_size()), (9, 9));

    let mut blocking = handle.clone_reader();
    let mut first = [0u8; 4];
    std::io::Read::read_exact(&mut blocking, &mut first).unwrap();
    assert_eq!(&first, b"1234");

    let mut asynchronous = handle.clone_reader();
    let mut rest = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut asynchronous, &mut rest).await.unwrap();
    assert_eq!(rest, b"56789", "both handles read the same stream");
    assert_eq!(handle.as_ref().unwrap().e_tag().string(), DIGITS_MD5);
}

#[test]
fn the_handles_of_a_missing_reader_panic_instead_of_answering() {
    let nil: Option<Arc<Reader>> = None;
    let messages = [
        catch_panic(|| nil.size()).expect_err("size"),
        catch_panic(|| nil.actual_size()).expect_err("actual size"),
        catch_panic(|| drop(nil.clone_reader())).expect_err("a handle"),
    ];
    for message in messages {
        assert!(message.contains("nil hash.Reader"), "{message}");
    }
}

#[test]
fn the_sha256_helper_hashes_a_slice() {
    assert_eq!(hex::encode(sha256::sum256(b"abc")), ABC_SHA256);
    assert_eq!(hex::encode(sha256::sum256(b"")), EMPTY_SHA256);
}

#[tokio::test]
async fn a_failing_read_surfaces_through_the_async_handle() {
    let handle = Some(Arc::new(new_reader(&ctx(), src(DIGITS), Options { size: 4, actual_size: 4, ..Default::default() }).unwrap()));
    let mut io = handle.clone_reader();
    let mut out = Vec::new();
    let error = tokio::io::AsyncReadExt::read_to_end(&mut io, &mut out).await.expect_err("9 bytes behind a size of 4");
    assert!(error.to_string().contains("more bytes"), "{error}");
}
