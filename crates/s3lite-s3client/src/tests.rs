//! Unit tests of crate-private helpers (the public behaviour is covered by `tests/it`).
use s3lite_time::Timestamp;
use crate::client::*;
use crate::pkg::credentials;
use crate::request::*;
use crate::types::*;
use std::time::Duration;

fn utc(text: &str) -> Timestamp {
    Timestamp(chrono::DateTime::parse_from_rfc3339(text).unwrap().with_timezone(&chrono::Utc))
}

#[test]
fn retryable_statuses_and_codes() {
    for status in [408u16, 429, 499, 500, 502, 503, 504, 520] {
        assert!(is_http_status_retryable(status), "{}", status);
    }
    for status in [200u16, 301, 400, 403, 404, 409, 501, 505] {
        assert!(!is_http_status_retryable(status), "{}", status);
    }
    for code in ["RequestError", "RequestTimeout", "Throttling", "ThrottlingException", "RequestLimitExceeded", "RequestThrottled", "InternalError", "ExpiredToken", "ExpiredTokenException", "SlowDown"] {
        assert!(is_s3_code_retryable(code), "{}", code);
    }
    assert!(!is_s3_code_retryable("AccessDenied"));
    assert!(!is_s3_code_retryable(""));
}

#[test]
fn request_errors_are_classified_by_kind() {
    use std::io::ErrorKind::*;
    let io = |k| anyhow::Error::new(std::io::Error::new(k, "boom"));
    for k in [TimedOut, ConnectionReset, ConnectionAborted, BrokenPipe, UnexpectedEof] {
        assert!(is_request_error_retryable(&io(k)), "{k:?}");
    }
    for k in [ConnectionRefused, AddrNotAvailable, NotConnected, PermissionDenied] {
        assert!(!is_request_error_retryable(&io(k)), "{k:?}");
    }
}

#[test]
fn request_errors_are_classified_by_message() {
    for message in ["connection closed before message completed", "Connection reset by peer", "unexpected EOF", "broken pipe", "request timed out", "TLS handshake timeout"] {
        assert!(is_request_error_retryable(&anyhow::anyhow!(message)), "{}", message);
    }
    assert!(!is_request_error_retryable(&anyhow::anyhow!("context canceled while reading")));
    assert!(!is_request_error_retryable(&anyhow::anyhow!("context deadline exceeded: timed out")));
    assert!(!is_request_error_retryable(&anyhow::anyhow!("something unrelated")));
    // an error response is a decision of the server, not a transport problem
    let er = anyhow::Error::new(ErrorResponse { code: "AccessDenied".into(), ..Default::default() });
    assert!(!is_request_error_retryable(&er));
}

#[tokio::test]
async fn reqwest_errors_are_classified_by_their_flags() {
    // builder error: never retried
    let error = reqwest::Client::new().get("http://[bad").build().unwrap_err();
    assert!(!is_request_error_retryable(&anyhow::Error::new(error)));
    // timeout: retried (a listener that accepts and never answers)
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let keep = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        tokio::time::sleep(Duration::from_secs(5)).await;
        drop(stream);
    });
    let error = reqwest::Client::builder().timeout(Duration::from_millis(100)).build().unwrap().get(&url).send().await.unwrap_err();
    assert!(error.is_timeout());
    assert!(is_request_error_retryable(&anyhow::Error::new(error)));
    keep.abort();
}

#[tokio::test(start_paused = true)]
async fn retry_sleep_backs_off_with_jitter_and_a_cap() {
    let t0 = tokio::time::Instant::now();
    retry_sleep(1).await;
    let first = t0.elapsed();
    assert!(first >= Duration::from_millis(100) && first <= Duration::from_millis(200), "{first:?}");
    let t1 = tokio::time::Instant::now();
    retry_sleep(3).await;
    let third = t1.elapsed();
    assert!(third >= Duration::from_millis(400) && third <= Duration::from_millis(800), "{third:?}");
    let t2 = tokio::time::Instant::now();
    retry_sleep(50).await;
    let capped = t2.elapsed();
    assert!(capped >= Duration::from_millis(500) && capped <= Duration::from_secs(1), "{capped:?}");
    retry_sleep(0).await;
    retry_sleep(i32::MIN).await;
}

#[test]
fn http_dates_parse_in_the_three_http_formats_and_iso() {
    let want = utc("1994-11-06T08:49:37Z");
    assert_eq!(parse_http_time("Sun, 06 Nov 1994 08:49:37 GMT").unwrap(), want);
    assert_eq!(parse_http_time("Sunday, 06-Nov-94 08:49:37 GMT").unwrap(), want);
    assert_eq!(parse_http_time("Sun Nov  6 08:49:37 1994").unwrap(), want);
    assert_eq!(parse_http_time("1994-11-06T08:49:37Z").unwrap(), want);
    assert_eq!(parse_http_time("  Sun, 06 Nov 1994 08:49:37 GMT  ").unwrap(), want);
    assert!(parse_http_time("").is_none());
    assert!(parse_http_time("   ").is_none());
    assert!(parse_http_time("yesterday").is_none());
}

#[test]
fn iso_dates_parse_and_times_format() {
    let want = utc("1994-11-06T08:49:37Z");
    assert_eq!(parse_iso_time("2024-01-02T03:04:05.250Z").unwrap().timestamp_subsec_millis(), 250);
    assert!(parse_iso_time("nope").is_none());
    assert_eq!(format_http_time(&want), "Sun, 06 Nov 1994 08:49:37 GMT");
    assert_eq!(format_rfc3339_nano(&utc("2024-01-02T03:04:05Z")), "2024-01-02T03:04:05Z");
    assert_eq!(format_rfc3339_nano(&utc("2024-01-02T03:04:05.123456789Z")), "2024-01-02T03:04:05.123456789Z");
    assert!(go_time0().is_zero());
}

#[test]
fn header_keys_are_canonicalised() {
    assert_eq!(canonical_header_key("content-type"), "Content-Type");
    assert_eq!(canonical_header_key("x-amz-META-a"), "X-Amz-Meta-A");
    assert_eq!(canonical_header_key(""), "");
    assert_eq!(percent_decode("a%20b%2Fc+d"), "a b/c+d");
    assert_eq!(percent_decode("%FF"), "\u{fffd}");
    assert_eq!(trim_etag("\"abc\""), "abc");
    assert_eq!(trim_etag("abc"), "abc");
}

#[test]
fn argument_errors_are_error_responses() {
    for (element, code, status) in [(err_invalid_argument("x"), "InvalidArgument", 400), (err_invalid_bucket_name("x"), "InvalidBucketName", 400), (err_invalid_object_name("x"), "NoSuchKey", 404)] {
        let er = to_error_response(&element);
        assert_eq!((er.code.as_str(), er.status_code, er.message.as_str(), er.request_id.as_str()), (code, status, "x", "s3.lite"));
    }
    let error = err_unexpected_eof(3, 10, "b", "o");
    assert_eq!((error.code.as_str(), error.status_code, error.bucket_name.as_str(), error.key.as_str()), ("UnexpectedEOF", 400, "b", "o"));
    assert_eq!(error.message, "Data read 3 is not equal to the size 10 of the input Reader.");
    assert!(check_bucket("ab").is_err() && check_bucket("abc").is_ok());
    assert!(check_object("").is_err() && check_object("o").is_ok());
}

#[test]
fn object_info_rejects_a_bad_content_length() {
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert("content-length", "12x".parse().unwrap());
    let error = to_object_info("b", "o", &headers).unwrap_err();
    let er = to_error_response(&error);
    assert_eq!((er.code.as_str(), er.bucket_name.as_str(), er.key.as_str()), ("InternalError", "b", "o"));
    assert!(er.message.starts_with("Content-Length is not an integer"), "{}", er.message);
    // no headers at all: size is unknown
    let i = to_object_info("b", "o", &reqwest::header::HeaderMap::new()).unwrap();
    assert_eq!(i.size, -1);
    assert!(i.last_modified.is_zero());
    assert!(i.restore.is_none());
    let hm = header_map_of(&headers);
    assert_eq!(hm.get_value("Content-Length"), "12x");
}

#[test]
fn request_meta_builders_accumulate() {
    let mut hm = std::collections::HashMap::new();
    hm.insert("B".to_string(), vec!["2".to_string(), "3".to_string()]);
    hm.insert("A".to_string(), vec!["1".to_string()]);
    let meta = ReqMeta::new("bucket", "obj").query("k", "v").header("H", "x").header_map(&hm).xml_body(b"<a/>".to_vec());
    assert_eq!((meta.bucket.as_str(), meta.object.as_str()), ("bucket", "obj"));
    assert_eq!(meta.query, vec![("k".to_string(), "v".to_string())]);
    assert_eq!(meta.headers.iter().map(|(k, value)| format!("{k}={value}")).collect::<Vec<_>>(), ["H=x", "A=1", "B=2", "B=3"]);
    assert_eq!(meta.md5, "8BnumgOXiv+fm3jQ3fPttw==");
    assert_eq!(meta.sha256.len(), 64);
    assert_eq!(&meta.body[..], b"<a/>");
}

fn inner(endpoint: &str, secure: bool, region: &str, lookup: BucketLookupType) -> ClientInner {
    let (scheme, host) = (if secure { "https" } else { "http" }, endpoint);
    let (host, path) = match host.split_once('/') {
        Some((host, port)) => (host.to_string(), format!("/{port}")),
        None => (host.to_string(), String::new()),
    };
    ClientInner::new(
        URL { scheme: scheme.into(), host: host, path: path, raw_query: String::new() },
        ClientOptions { creds: credentials::new_static_v4("AK", "SK", ""), secure: secure, region: region.into(), bucket_lookup: lookup, ..Default::default() },
    )
    .unwrap()
}

#[test]
fn target_selects_virtual_host_or_path_style() {
    let amazon = inner("s3.eu-west-1.amazonaws.com", true, "", BUCKET_LOOKUP_AUTO);
    assert_eq!(amazon.target("bkt", "a b"), ("bkt.s3.eu-west-1.amazonaws.com".to_string(), "/a%20b".to_string()));
    assert_eq!(amazon.target("my.bkt", "o"), ("s3.eu-west-1.amazonaws.com".to_string(), "/my.bkt/o".to_string()), "dots force path style over https");
    assert_eq!(amazon.target("", ""), ("s3.eu-west-1.amazonaws.com".to_string(), "/".to_string()));
    let prefixed = inner("localhost:9000/base/", false, "", BUCKET_LOOKUP_AUTO);
    assert_eq!(prefixed.target("bkt", "o"), ("localhost:9000".to_string(), "/base/bkt/o".to_string()));
    assert_eq!(prefixed.target("", ""), ("localhost:9000".to_string(), "/base/".to_string()));
    assert!(amazon.secure() && !prefixed.secure());
}

#[test]
fn target_honours_the_bucket_lookup_option_and_builds_urls() {
    let amazon = inner("s3.eu-west-1.amazonaws.com", true, "", BUCKET_LOOKUP_AUTO);
    let forced = inner("localhost:9000", false, "", BUCKET_LOOKUP_DNS);
    assert_eq!(forced.target("bkt", "o").0, "bkt.localhost:9000");
    let path = inner("s3.amazonaws.com", true, "", BUCKET_LOOKUP_PATH);
    assert_eq!(path.target("bkt", "o"), ("s3.amazonaws.com".to_string(), "/bkt/o".to_string()));
    assert_eq!(amazon.make_url("h", "/p", &[("a".to_string(), "b c".to_string())]), "https://h/p?a=b%20c");
    assert_eq!(amazon.make_url("h", "/p", &[]), "https://h/p");
}

fn static_creds() -> credentials::Value {
    credentials::Value { access_key_id: "AK".into(), secret_access_key: "SK".into(), ..Default::default() }
}

/// Signs `GET bkt/o` with the `us-east-1` V4 signer; returns the URL and the Authorization header.
fn signed_get(client: &ClientInner) -> (String, Option<String>) {
    let creds = static_creds();
    let metadata = ReqMeta::new("bkt", "o");
    let (url, headers) = client.prepare("GET", &metadata, &Signing::new("us-east-1", &creds), "UNSIGNED-PAYLOAD");
    (url, headers.into_iter().find(|(k, _)| k == "Authorization").map(|(_, value)| value))
}

#[test]
fn signing_covers_the_payload_hash_header_over_https() {
    let https = inner("example.com:443", true, "us-east-1", BUCKET_LOOKUP_PATH);
    let creds = static_creds();
    let (url, headers) = https.prepare("GET", &ReqMeta::new("bkt", "o"), &Signing::new("us-east-1", &creds), "UNSIGNED-PAYLOAD");
    assert_eq!(url, "https://example.com:443/bkt/o");
    let auth = headers.iter().find(|(k, _)| k == "Authorization").unwrap();
    assert!(auth.1.contains("SignedHeaders=host;x-amz-content-sha256;x-amz-date"), "{}", auth.1);
    assert!(headers.iter().any(|(k, value)| k == "X-Amz-Content-Sha256" && value == "UNSIGNED-PAYLOAD"));
}

#[test]
fn signing_strips_default_ports_from_the_signed_host() {
    let http = inner("example.com:80", false, "us-east-1", BUCKET_LOOKUP_PATH);
    let other = inner("example.com:8080", false, "us-east-1", BUCKET_LOOKUP_PATH);
    assert_ne!(signed_get(&http).1, signed_get(&other).1);
}

#[test]
fn v2_signing_uses_the_resource_path_with_the_bucket_for_virtual_host_style() {
    let v2 = credentials::Value { signer_type: credentials::SIGNATURE_V2, ..static_creds() };
    let virt = inner("s3.amazonaws.com", true, "us-east-1", BUCKET_LOOKUP_AUTO);
    let (url, headers) = virt.prepare("GET", &ReqMeta::new("bkt", "o"), &Signing::new("us-east-1", &v2), "");
    assert_eq!(url, "https://bkt.s3.amazonaws.com/o");
    assert!(headers.iter().any(|(k, value)| k == "Authorization" && value.starts_with("AWS AK:")));
}

#[test]
fn an_md5_on_the_meta_becomes_a_header() {
    let https = inner("example.com:443", true, "us-east-1", BUCKET_LOOKUP_PATH);
    let creds = static_creds();
    let mut with_md5 = ReqMeta::new("bkt", "o");
    with_md5.md5 = "abc".into();
    assert!(https.prepare("PUT", &with_md5, &Signing::new("us-east-1", &creds), "x").1.iter().any(|(k, value)| k == "Content-Md5" && value == "abc"));
}

#[test]
fn the_offline_flag_is_only_tracked_while_a_health_check_runs() {
    let https = inner("example.com:443", true, "us-east-1", BUCKET_LOOKUP_PATH);
    assert!(!https.is_offline());
    https.mark_offline();
    assert!(!https.is_offline(), "health checking is not active");
    *https.hc_stop.lock() = Some(std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)));
    https.mark_offline();
    assert!(https.is_offline());
}

#[tokio::test]
async fn regions_come_from_options_the_endpoint_or_the_cache() {
    let fixed = inner("example.com", false, "ap-south-1", BUCKET_LOOKUP_PATH);
    assert_eq!(fixed.bucket_region("bkt").await.unwrap(), "ap-south-1");
    assert_eq!(fixed.bucket_region_cached("bkt"), "ap-south-1");
    let amazon = inner("s3.eu-west-3.amazonaws.com", true, "", BUCKET_LOOKUP_AUTO);
    assert_eq!(amazon.bucket_region("bkt").await.unwrap(), "eu-west-3");
    assert_eq!(amazon.bucket_region_cached("bkt"), "eu-west-3");
    let open = inner("example.com", false, "", BUCKET_LOOKUP_PATH);
    assert_eq!(open.bucket_region("").await.unwrap(), "us-east-1", "service level calls use the default region");
    open.bucket_loc.lock().insert("bkt".into(), "cached-1".into());
    assert_eq!(open.bucket_region("bkt").await.unwrap(), "cached-1");
    assert_eq!(open.bucket_region_cached("bkt"), "cached-1");
    assert_eq!(open.bucket_region_cached("other"), "us-east-1");
    assert_eq!(open.max_retries(), crate::types::DEFAULT_MAX_RETRY);
    assert!(open.user_agent().contains("s3client/v7.0.0"));
}

#[test]
fn part_sizes_fit_the_part_count_limits() {
    // an explicit part size larger than the object means one part
    assert_eq!(optimal_part_info(10, 20).unwrap(), (1, 10, 10));
    // explicit part size, two parts
    let ps = 6 * 1024 * 1024u64;
    assert_eq!(optimal_part_info(ps as i64 + 1, ps).unwrap(), (2, ps as i64, 1));
    // automatic: at least the minimum part size, last part is the remainder
    let (n, size, last) = optimal_part_info(100 * 1024 * 1024, 0).unwrap();
    assert_eq!((n, size, last), (7, 16 * 1024 * 1024, 4 * 1024 * 1024));
    // an explicit size below the absolute minimum is raised
    let (n, size, _) = optimal_part_info(11 * 1024 * 1024, 1024 * 1024).unwrap();
    assert_eq!((n, size), (3, 5 * 1024 * 1024));
    // too many parts / too large
    assert!(optimal_part_info(10 * 1024 * 1024 * 10001, 10 * 1024 * 1024).is_err());
    assert_eq!(to_error_response(&optimal_part_info(MAX_MULTIPART_PUT_OBJECT_SIZE + 1, 0).unwrap_err()).code, "EntityTooLarge");
    // the largest object spreads over the maximum number of parts
    let (n, _, _) = optimal_part_info(MAX_MULTIPART_PUT_OBJECT_SIZE, 0).unwrap();
    assert!(n as i64 <= MAX_PARTS_COUNT);
}

#[test]
fn checksum_of_an_unknown_type_is_empty() {
    assert_eq!(checksum_base64(CHECKSUM_NONE, b"data"), "");
    assert_eq!(checksum_base64(CHECKSUM_CRC32, b"123456789"), "y/Q5Jg==");
    assert_eq!(checksum_base64(CHECKSUM_CRC32_C, b"123456789"), "4waSgw==");
}

#[test]
fn list_results_decode_url_encoding_and_synthesise_markers() {
    let body = b"<ListBucketResult><EncodingType>url</EncodingType><IsTruncated>true</IsTruncated><Contents><Key>b%20c</Key></Contents><CommonPrefixes><Prefix>a%2F</Prefix></CommonPrefixes></ListBucketResult>";
    let result = parse_list_result(body, "bkt", false).unwrap();
    assert_eq!(result.contents[0].key, "b c");
    assert_eq!(result.next_continuation_token, "b c", "greater of last key and last prefix");
    let v2 = parse_list_result(body, "bkt", true).unwrap();
    assert_eq!(v2.next_continuation_token, "");
    let plain = parse_list_result(b"<ListBucketResult><Contents><Key>b%20c</Key></Contents></ListBucketResult>", "bkt", true).unwrap();
    assert_eq!(plain.contents[0].key, "b%20c", "without url encoding the key is verbatim");
    let error = parse_list_result(b"<Error><Code>X</Code><Message>m</Message></Error>", "bkt", true).unwrap_err();
    assert_eq!(to_error_response(&error).code, "X");
    assert!(parse_list_result(b"<<", "bkt", true).is_err());
}

#[test]
fn part_number_and_kms_header_helpers() {
    assert!(check_part_number(1).is_ok() && check_part_number(10000).is_ok());
    let error = check_part_number(10001).unwrap_err();
    assert_eq!(to_error_response(&error).message, "Too many parts for the multipart upload");
    let mut headers = vec![("X-Amz-Server-Side-Encryption-Aws-Kms-Key-Id".to_string(), "k".to_string()), ("X-Other".to_string(), "v".to_string())];
    drop_kms_key_for_amazon("s3.amazonaws.com", &mut headers);
    assert_eq!(headers, vec![("X-Other".to_string(), "v".to_string())]);
    let mut kept = vec![("x-amz-server-side-encryption-aws-kms-key-id".to_string(), "k".to_string())];
    drop_kms_key_for_amazon("play.example.com:9000", &mut kept);
    assert_eq!(kept.len(), 1, "only amazon endpoints reject the key id");
}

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
