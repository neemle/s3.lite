use s3lite_time::Timestamp;
use crate::client::{check_part_number, drop_kms_key_for_amazon, optimal_part_info};
use crate::pkg::credentials;
use crate::request::{
    ClientInner, ReqMeta, Signing, canonical_header_key, check_bucket, check_object,
    err_invalid_argument, err_invalid_bucket_name, err_invalid_object_name, err_unexpected_eof,
    format_rfc3339_nano, go_time0, is_http_status_retryable, is_request_error_retryable,
    is_s3_code_retryable, new_http_client, parse_http_time, parse_iso_time, percent_decode,
    read_some, resp_to_error, retry_sleep, trim_etag,
};
use crate::types::{
    BUCKET_LOOKUP_AUTO, BUCKET_LOOKUP_DNS, BUCKET_LOOKUP_PATH, BucketLookupType, ClientOptions,
    ErrorResponse, MAX_MULTIPART_PUT_OBJECT_SIZE, MAX_PARTS_COUNT, URL, to_error_response,
};
use std::time::Duration;

#[tokio::test]
async fn reading_into_an_empty_buffer_reads_nothing() {
    let mut reader = std::io::Cursor::new(vec![1u8, 2, 3]);
    assert_eq!(read_some(&mut reader, &mut []).await.unwrap(), 0);
    let mut one = [0u8; 1];
    assert_eq!(read_some(&mut reader, &mut one).await.unwrap(), 1);
    let mut empty = std::io::Cursor::new(Vec::<u8>::new());
    assert_eq!(read_some(&mut empty, &mut one).await.unwrap(), 0, "end of stream reads as zero bytes");
}

#[test]
fn helper_thread_panics_become_errors() {
    use crate::pkg::credentials::{on_helper_thread, HttpResp};
    let ok = || HttpResp { status: 204, body: vec![] };
    assert_eq!(on_helper_thread(Box::new(move || Ok(ok()))).unwrap().status, 204);
    let error = on_helper_thread(Box::new(|| panic!("static message"))).unwrap_err();
    assert!(error.to_string().contains("helper thread panicked: static message"), "{}", error);
    let seven = std::hint::black_box(7);
    let error = on_helper_thread(Box::new(move || panic!("formatted {seven}"))).unwrap_err();
    assert!(error.to_string().contains("formatted 7"), "{}", error);
    let error = on_helper_thread(Box::new(|| std::panic::panic_any(42u8))).unwrap_err();
    assert!(error.to_string().contains("non-string panic payload"), "{}", error);
    assert_eq!(on_helper_thread(Box::new(|| Err(anyhow::anyhow!("job error")))).unwrap_err().to_string(), "job error");
}

#[test]
fn error_responses_for_statuses_outside_the_http_range() {
    let error = resp_to_error(42, &reqwest::header::HeaderMap::new(), b"", "bkt", "");
    assert_eq!((error.code.as_str(), error.message.as_str(), error.status_code, error.bucket_name.as_str()), ("42", "42", 42, "bkt"));
    // a valid status without a canonical reason keeps the bare number in front
    let error = resp_to_error(299, &reqwest::header::HeaderMap::new(), b"", "bkt", "");
    assert_eq!(error.code, "299");
}
