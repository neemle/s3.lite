//! Unit tests of crate-private helpers (the public behaviour is covered by `tests/it`).
use crate::client::*;
use crate::pkg::credentials;
use crate::request::*;
use crate::snowball::*;
use crate::types::*;
use crate::vendor::time::GoTime;
use std::time::Duration;

fn utc(s: &str) -> crate::domain::kernel::gotime::Time {
    crate::domain::kernel::gotime::Time(chrono::DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&chrono::Utc))
}

#[test]
fn retryable_statuses_and_codes() {
    for s in [408u16, 429, 499, 500, 502, 503, 504, 520] {
        assert!(isHTTPStatusRetryable(s), "{}", s);
    }
    for s in [200u16, 301, 400, 403, 404, 409, 501, 505] {
        assert!(!isHTTPStatusRetryable(s), "{}", s);
    }
    for c in ["RequestError", "RequestTimeout", "Throttling", "ThrottlingException", "RequestLimitExceeded", "RequestThrottled", "InternalError", "ExpiredToken", "ExpiredTokenException", "SlowDown"] {
        assert!(isS3CodeRetryable(c), "{}", c);
    }
    assert!(!isS3CodeRetryable("AccessDenied"));
    assert!(!isS3CodeRetryable(""));
}

#[test]
fn request_errors_are_classified_by_kind_and_message() {
    use std::io::ErrorKind::*;
    let io = |k| anyhow::Error::new(std::io::Error::new(k, "boom"));
    for k in [TimedOut, ConnectionReset, ConnectionAborted, BrokenPipe, UnexpectedEof] {
        assert!(isRequestErrorRetryable(&io(k)), "{:?}", k);
    }
    for k in [ConnectionRefused, AddrNotAvailable, NotConnected] {
        assert!(!isRequestErrorRetryable(&io(k)), "{:?}", k);
    }
    assert!(!isRequestErrorRetryable(&io(PermissionDenied)));
    for m in ["connection closed before message completed", "Connection reset by peer", "unexpected EOF", "broken pipe", "request timed out", "TLS handshake timeout"] {
        assert!(isRequestErrorRetryable(&anyhow::anyhow!(m)), "{}", m);
    }
    assert!(!isRequestErrorRetryable(&anyhow::anyhow!("context canceled while reading")));
    assert!(!isRequestErrorRetryable(&anyhow::anyhow!("context deadline exceeded: timed out")));
    assert!(!isRequestErrorRetryable(&anyhow::anyhow!("something unrelated")));
    // an error response is a decision of the server, not a transport problem
    let er = anyhow::Error::new(ErrorResponse { Code: "AccessDenied".into(), ..Default::default() });
    assert!(!isRequestErrorRetryable(&er));
}

#[tokio::test]
async fn reqwest_errors_are_classified_by_their_flags() {
    // builder error: never retried
    let e = reqwest::Client::new().get("http://[bad").build().unwrap_err();
    assert!(!isRequestErrorRetryable(&anyhow::Error::new(e)));
    // timeout: retried (a listener that accepts and never answers)
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", l.local_addr().unwrap());
    let keep = tokio::spawn(async move {
        let (s, _) = l.accept().await.unwrap();
        tokio::time::sleep(Duration::from_secs(5)).await;
        drop(s);
    });
    let e = reqwest::Client::builder().timeout(Duration::from_millis(100)).build().unwrap().get(&url).send().await.unwrap_err();
    assert!(e.is_timeout());
    assert!(isRequestErrorRetryable(&anyhow::Error::new(e)));
    keep.abort();
}

#[tokio::test(start_paused = true)]
async fn retry_sleep_backs_off_with_jitter_and_a_cap() {
    let t0 = tokio::time::Instant::now();
    retrySleep(1).await;
    let first = t0.elapsed();
    assert!(first >= Duration::from_millis(100) && first <= Duration::from_millis(200), "{:?}", first);
    let t1 = tokio::time::Instant::now();
    retrySleep(3).await;
    let third = t1.elapsed();
    assert!(third >= Duration::from_millis(400) && third <= Duration::from_millis(800), "{:?}", third);
    let t2 = tokio::time::Instant::now();
    retrySleep(50).await;
    let capped = t2.elapsed();
    assert!(capped >= Duration::from_millis(500) && capped <= Duration::from_secs(1), "{:?}", capped);
    retrySleep(0).await;
    retrySleep(i32::MIN).await;
}

#[test]
fn http_dates_parse_in_the_three_http_formats_and_iso() {
    let want = utc("1994-11-06T08:49:37Z");
    assert_eq!(parseHTTPTime("Sun, 06 Nov 1994 08:49:37 GMT").unwrap(), want);
    assert_eq!(parseHTTPTime("Sunday, 06-Nov-94 08:49:37 GMT").unwrap(), want);
    assert_eq!(parseHTTPTime("Sun Nov  6 08:49:37 1994").unwrap(), want);
    assert_eq!(parseHTTPTime("1994-11-06T08:49:37Z").unwrap(), want);
    assert_eq!(parseHTTPTime("  Sun, 06 Nov 1994 08:49:37 GMT  ").unwrap(), want);
    assert!(parseHTTPTime("").is_none());
    assert!(parseHTTPTime("   ").is_none());
    assert!(parseHTTPTime("yesterday").is_none());
    assert_eq!(parseISOTime("2024-01-02T03:04:05.250Z").unwrap().timestamp_subsec_millis(), 250);
    assert!(parseISOTime("nope").is_none());
    assert_eq!(formatHTTPTime(&want), "Sun, 06 Nov 1994 08:49:37 GMT");
    assert_eq!(formatRFC3339Nano(&utc("2024-01-02T03:04:05Z")), "2024-01-02T03:04:05Z");
    assert_eq!(formatRFC3339Nano(&utc("2024-01-02T03:04:05.123456789Z")), "2024-01-02T03:04:05.123456789Z");
    assert!(goTime0().IsZero());
}

#[test]
fn header_keys_are_canonicalised() {
    assert_eq!(canonicalHeaderKey("content-type"), "Content-Type");
    assert_eq!(canonicalHeaderKey("x-amz-META-a"), "X-Amz-Meta-A");
    assert_eq!(canonicalHeaderKey(""), "");
    assert_eq!(percent_decode("a%20b%2Fc+d"), "a b/c+d");
    assert_eq!(percent_decode("%FF"), "\u{fffd}");
    assert_eq!(trimEtag("\"abc\""), "abc");
    assert_eq!(trimEtag("abc"), "abc");
}

#[test]
fn argument_errors_are_error_responses() {
    for (e, code, status) in [(errInvalidArgument("x"), "InvalidArgument", 400), (errInvalidBucketName("x"), "InvalidBucketName", 400), (errInvalidObjectName("x"), "NoSuchKey", 404)] {
        let er = ToErrorResponse(&e);
        assert_eq!((er.Code.as_str(), er.StatusCode, er.Message.as_str(), er.RequestID.as_str()), (code, status, "x", "s3.lite"));
    }
    let u = ErrUnexpectedEOF(3, 10, "b", "o");
    assert_eq!((u.Code.as_str(), u.StatusCode, u.BucketName.as_str(), u.Key.as_str()), ("UnexpectedEOF", 400, "b", "o"));
    assert_eq!(u.Message, "Data read 3 is not equal to the size 10 of the input Reader.");
    assert!(checkBucket("ab").is_err() && checkBucket("abc").is_ok());
    assert!(checkObject("").is_err() && checkObject("o").is_ok());
}

#[test]
fn object_info_rejects_a_bad_content_length() {
    let mut h = reqwest::header::HeaderMap::new();
    h.insert("content-length", "12x".parse().unwrap());
    let e = toObjectInfo("b", "o", &h).unwrap_err();
    let er = ToErrorResponse(&e);
    assert_eq!((er.Code.as_str(), er.BucketName.as_str(), er.Key.as_str()), ("InternalError", "b", "o"));
    assert!(er.Message.starts_with("Content-Length is not an integer"), "{}", er.Message);
    // no headers at all: size is unknown
    let i = toObjectInfo("b", "o", &reqwest::header::HeaderMap::new()).unwrap();
    assert_eq!(i.Size, -1);
    assert!(i.LastModified.IsZero());
    assert!(i.Restore.is_none());
    let hm = headerMapOf(&h);
    assert_eq!(hm.Get("Content-Length"), "12x");
}

#[test]
fn request_meta_builders_accumulate() {
    let mut hm = std::collections::HashMap::new();
    hm.insert("B".to_string(), vec!["2".to_string(), "3".to_string()]);
    hm.insert("A".to_string(), vec!["1".to_string()]);
    let m = ReqMeta::new("bucket", "obj").q("k", "v").h("H", "x").headerMap(&hm).xmlBody(b"<a/>".to_vec());
    assert_eq!((m.bucket.as_str(), m.object.as_str()), ("bucket", "obj"));
    assert_eq!(m.query, vec![("k".to_string(), "v".to_string())]);
    assert_eq!(m.headers.iter().map(|(k, v)| format!("{}={}", k, v)).collect::<Vec<_>>(), ["H=x", "A=1", "B=2", "B=3"]);
    assert_eq!(m.md5, "8BnumgOXiv+fm3jQ3fPttw==");
    assert_eq!(m.sha256.len(), 64);
    assert_eq!(&m.body[..], b"<a/>");
}

fn inner(endpoint: &str, secure: bool, region: &str, lookup: BucketLookupType) -> ClientInner {
    let (scheme, host) = (if secure { "https" } else { "http" }, endpoint);
    let (host, path) = match host.split_once('/') {
        Some((h, p)) => (h.to_string(), format!("/{}", p)),
        None => (host.to_string(), String::new()),
    };
    ClientInner::new(
        URL { Scheme: scheme.into(), Host: host, Path: path, RawQuery: String::new() },
        ClientOptions { Creds: credentials::NewStaticV4("AK", "SK", ""), Secure: secure, Region: region.into(), BucketLookup: lookup, ..Default::default() },
    )
    .unwrap()
}

#[test]
fn target_selects_virtual_host_or_path_style() {
    let amazon = inner("s3.eu-west-1.amazonaws.com", true, "", BucketLookupAuto);
    assert_eq!(amazon.target("bkt", "a b"), ("bkt.s3.eu-west-1.amazonaws.com".to_string(), "/a%20b".to_string()));
    assert_eq!(amazon.target("my.bkt", "o"), ("s3.eu-west-1.amazonaws.com".to_string(), "/my.bkt/o".to_string()), "dots force path style over https");
    assert_eq!(amazon.target("", ""), ("s3.eu-west-1.amazonaws.com".to_string(), "/".to_string()));
    let prefixed = inner("localhost:9000/base/", false, "", BucketLookupAuto);
    assert_eq!(prefixed.target("bkt", "o"), ("localhost:9000".to_string(), "/base/bkt/o".to_string()));
    assert_eq!(prefixed.target("", ""), ("localhost:9000".to_string(), "/base/".to_string()));
    let forced = inner("localhost:9000", false, "", BucketLookupDNS);
    assert_eq!(forced.target("bkt", "o").0, "bkt.localhost:9000");
    let path = inner("s3.amazonaws.com", true, "", BucketLookupPath);
    assert_eq!(path.target("bkt", "o"), ("s3.amazonaws.com".to_string(), "/bkt/o".to_string()));
    assert!(amazon.secure() && !prefixed.secure());
    assert_eq!(amazon.makeURL("h", "/p", &[("a".to_string(), "b c".to_string())]), "https://h/p?a=b%20c");
    assert_eq!(amazon.makeURL("h", "/p", &[]), "https://h/p");
}

#[test]
fn signing_strips_default_ports_and_tracks_offline_state() {
    let https = inner("example.com:443", true, "us-east-1", BucketLookupPath);
    let creds = credentials::Value { AccessKeyID: "AK".into(), SecretAccessKey: "SK".into(), ..Default::default() };
    let meta = ReqMeta::new("bkt", "o");
    let (url, headers) = https.prepare("GET", &meta, "us-east-1", &creds, "UNSIGNED-PAYLOAD");
    assert_eq!(url, "https://example.com:443/bkt/o");
    let auth = headers.iter().find(|(k, _)| k == "Authorization").unwrap();
    assert!(auth.1.contains("SignedHeaders=host;x-amz-content-sha256;x-amz-date"), "{}", auth.1);
    assert!(headers.iter().any(|(k, v)| k == "X-Amz-Content-Sha256" && v == "UNSIGNED-PAYLOAD"));
    let http = inner("example.com:80", false, "us-east-1", BucketLookupPath);
    let a = http.prepare("GET", &meta, "us-east-1", &creds, "UNSIGNED-PAYLOAD");
    let other = inner("example.com:8080", false, "us-east-1", BucketLookupPath).prepare("GET", &meta, "us-east-1", &creds, "UNSIGNED-PAYLOAD");
    assert_ne!(a.1.iter().find(|(k, _)| k == "Authorization"), other.1.iter().find(|(k, _)| k == "Authorization"));
    // V2 signing uses the resource path, with the bucket prepended for virtual host style
    let v2 = credentials::Value { SignerType: credentials::SignatureV2, ..creds.clone() };
    let virt = inner("s3.amazonaws.com", true, "us-east-1", BucketLookupAuto);
    let (url, headers) = virt.prepare("GET", &meta, "us-east-1", &v2, "");
    assert_eq!(url, "https://bkt.s3.amazonaws.com/o");
    assert!(headers.iter().any(|(k, v)| k == "Authorization" && v.starts_with("AWS AK:")));
    // an md5 on the meta becomes a header
    let mut with_md5 = ReqMeta::new("bkt", "o");
    with_md5.md5 = "abc".into();
    assert!(https.prepare("PUT", &with_md5, "us-east-1", &creds, "x").1.iter().any(|(k, v)| k == "Content-Md5" && v == "abc"));
    // offline flag is only tracked while a health check runs
    assert!(!https.isOffline());
    https.markOffline();
    assert!(!https.isOffline(), "health checking is not active");
    *https.hcStop.lock() = Some(std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)));
    https.markOffline();
    assert!(https.isOffline());
}

#[test]
fn presigning_over_https_and_virtual_host() {
    let c = inner("s3.amazonaws.com", true, "us-east-1", BucketLookupAuto);
    let creds = credentials::Value { AccessKeyID: "AK".into(), SecretAccessKey: "SK".into(), SessionToken: "T".into(), ..Default::default() };
    let u = c.presign("GET", &ReqMeta::new("bkt", "a b"), "us-east-1", &creds, 60);
    assert_eq!((u.Scheme.as_str(), u.Host.as_str(), u.Path.as_str()), ("https", "bkt.s3.amazonaws.com", "/a%20b"));
    assert!(u.RawQuery.contains("X-Amz-Security-Token=T"), "{}", u.RawQuery);
    let v2 = credentials::Value { SignerType: credentials::SignatureV2, ..creds.clone() };
    let u = c.presign("GET", &ReqMeta::new("bkt", "o"), "us-east-1", &v2, 60);
    assert!(u.RawQuery.contains("AWSAccessKeyId=AK") && u.RawQuery.contains("Signature="), "{}", u.RawQuery);
    let anon = credentials::Value::default();
    assert_eq!(c.presign("GET", &ReqMeta::new("bkt", "o").q("a", "b"), "us-east-1", &anon, 60).RawQuery, "a=b");
}

#[tokio::test]
async fn regions_come_from_options_the_endpoint_or_the_cache() {
    let fixed = inner("example.com", false, "ap-south-1", BucketLookupPath);
    assert_eq!(fixed.bucketRegion("bkt").await.unwrap(), "ap-south-1");
    assert_eq!(fixed.bucketRegionCached("bkt"), "ap-south-1");
    let amazon = inner("s3.eu-west-3.amazonaws.com", true, "", BucketLookupAuto);
    assert_eq!(amazon.bucketRegion("bkt").await.unwrap(), "eu-west-3");
    assert_eq!(amazon.bucketRegionCached("bkt"), "eu-west-3");
    let open = inner("example.com", false, "", BucketLookupPath);
    assert_eq!(open.bucketRegion("").await.unwrap(), "us-east-1", "service level calls use the default region");
    open.bucketLoc.lock().insert("bkt".into(), "cached-1".into());
    assert_eq!(open.bucketRegion("bkt").await.unwrap(), "cached-1");
    assert_eq!(open.bucketRegionCached("bkt"), "cached-1");
    assert_eq!(open.bucketRegionCached("other"), "us-east-1");
    assert_eq!(open.maxRetries(), crate::types::MaxRetry.load(std::sync::atomic::Ordering::SeqCst).max(1));
    assert!(open.userAgent().contains("s3client/v7.0.0"));
}

#[test]
fn part_sizes_fit_the_part_count_limits() {
    // an explicit part size larger than the object means one part
    assert_eq!(optimalPartInfo(10, 20).unwrap(), (1, 10, 10));
    // explicit part size, two parts
    let ps = 6 * 1024 * 1024u64;
    assert_eq!(optimalPartInfo(ps as i64 + 1, ps).unwrap(), (2, ps as i64, 1));
    // automatic: at least the minimum part size, last part is the remainder
    let (n, size, last) = optimalPartInfo(100 * 1024 * 1024, 0).unwrap();
    assert_eq!((n, size, last), (7, 16 * 1024 * 1024, 4 * 1024 * 1024));
    // an explicit size below the absolute minimum is raised
    let (n, size, _) = optimalPartInfo(11 * 1024 * 1024, 1024 * 1024).unwrap();
    assert_eq!((n, size), (3, 5 * 1024 * 1024));
    // too many parts / too large
    assert!(optimalPartInfo(10 * 1024 * 1024 * 10001, 10 * 1024 * 1024).is_err());
    assert_eq!(ToErrorResponse(&optimalPartInfo(maxMultipartPutObjectSize + 1, 0).unwrap_err()).Code, "EntityTooLarge");
    // the largest object spreads over the maximum number of parts
    let (n, _, _) = optimalPartInfo(maxMultipartPutObjectSize, 0).unwrap();
    assert!(n as i64 <= maxPartsCount);
}

#[test]
fn checksum_of_an_unknown_type_is_empty() {
    assert_eq!(checksumBase64(ChecksumNone, b"data"), "");
    assert_eq!(checksumBase64(ChecksumCRC32, b"123456789"), "y/Q5Jg==");
    assert_eq!(checksumBase64(ChecksumCRC32C, b"123456789"), "4waSgw==");
}

#[test]
fn list_results_decode_url_encoding_and_synthesise_markers() {
    let body = b"<ListBucketResult><EncodingType>url</EncodingType><IsTruncated>true</IsTruncated><Contents><Key>b%20c</Key></Contents><CommonPrefixes><Prefix>a%2F</Prefix></CommonPrefixes></ListBucketResult>";
    let r = parseListResult(body, "bkt", false).unwrap();
    assert_eq!(r.Contents[0].Key, "b c");
    assert_eq!(r.NextContinuationToken, "b c", "greater of last key and last prefix");
    let v2 = parseListResult(body, "bkt", true).unwrap();
    assert_eq!(v2.NextContinuationToken, "");
    let plain = parseListResult(b"<ListBucketResult><Contents><Key>b%20c</Key></Contents></ListBucketResult>", "bkt", true).unwrap();
    assert_eq!(plain.Contents[0].Key, "b%20c", "without url encoding the key is verbatim");
    let err = parseListResult(b"<Error><Code>X</Code><Message>m</Message></Error>", "bkt", true).unwrap_err();
    assert_eq!(ToErrorResponse(&err).Code, "X");
    assert!(parseListResult(b"<<", "bkt", true).is_err());
}

#[test]
fn tar_building_blocks() {
    let r = paxRecord("path", "abc");
    assert_eq!(String::from_utf8(r.clone()).unwrap(), format!("{} path=abc\n", r.len()));
    let r = paxRecord("minio.metadata.Content-Type", &"x".repeat(100));
    assert_eq!(String::from_utf8(r.clone()).unwrap().split(' ').next().unwrap().parse::<usize>().unwrap(), r.len());
    // the record length is self-describing at every digit boundary
    for n in [1usize, 5, 6, 90, 91, 92, 93, 94, 95, 96, 97, 98, 99, 100, 990, 991, 992, 993, 994] {
        let r = paxRecord("k", &"v".repeat(n));
        let text = String::from_utf8(r.clone()).unwrap();
        assert_eq!(text.split(' ').next().unwrap().parse::<usize>().unwrap(), r.len(), "n={}", n);
    }
    let mut out = Vec::new();
    tarAppend(&mut out, "a/b.txt", b"hello", 0, &[("minio.versionId".into(), "v1".into())]);
    assert_eq!(out.len() % 512, 0);
    assert_eq!(&out[257..262], b"ustar");
    // names over 100 bytes travel as PAX path records
    let mut long = Vec::new();
    tarAppend(&mut long, &"n".repeat(150), b"", 5, &[]);
    assert_eq!(long[156], b'x');
    // octal fields truncate to the field width, header sizes of 8 GiB and more use the PAX size record
    let h = tarHeader("big", 1 << 33, -5, b'0');
    assert_eq!(&h[124..135], b"00000000000");
    assert_eq!(&h[136..147], b"00000000000", "negative mtime clamps to zero");
    let mut f = [0u8; 4];
    octal(&mut f, 0o7777);
    assert_eq!(&f, b"777\0");
    let mut g = [0xffu8; 6];
    octal(&mut g, 0o12);
    assert_eq!(&g, b"00012\0");
    let mut padded = Vec::new();
    pad512(&mut padded, 512);
    assert!(padded.is_empty());
    pad512(&mut padded, 1);
    assert_eq!(padded.len(), 511);
}

#[test]
fn snowball_content_readers() {
    assert!(contentReader(&42u8).is_none());
    assert!(contentReader(&String::from("s")).is_some());
    assert!(contentReader(&std::io::Cursor::new(vec![1u8])).is_some());
    assert!(contentReader(&bytes::Bytes::from_static(b"b")).is_some());
    assert!(contentReader(&vec![1u8]).is_some());
}

#[test]
fn part_number_and_kms_header_helpers() {
    assert!(checkPartNumber(1).is_ok() && checkPartNumber(10000).is_ok());
    let e = checkPartNumber(10001).unwrap_err();
    assert_eq!(ToErrorResponse(&e).Message, "Too many parts for the multipart upload");
    let mut h = vec![("X-Amz-Server-Side-Encryption-Aws-Kms-Key-Id".to_string(), "k".to_string()), ("X-Other".to_string(), "v".to_string())];
    dropKmsKeyForAmazon("s3.amazonaws.com", &mut h);
    assert_eq!(h, vec![("X-Other".to_string(), "v".to_string())]);
    let mut kept = vec![("x-amz-server-side-encryption-aws-kms-key-id".to_string(), "k".to_string())];
    dropKmsKeyForAmazon("play.example.com:9000", &mut kept);
    assert_eq!(kept.len(), 1, "only amazon endpoints reject the key id");
}

#[tokio::test]
async fn reading_into_an_empty_buffer_reads_nothing() {
    let mut r = std::io::Cursor::new(vec![1u8, 2, 3]);
    assert_eq!(readSome(&mut r, &mut []).await.unwrap(), 0);
    let mut one = [0u8; 1];
    assert_eq!(readSome(&mut r, &mut one).await.unwrap(), 1);
    let mut empty = std::io::Cursor::new(Vec::<u8>::new());
    assert_eq!(readSome(&mut empty, &mut one).await.unwrap(), 0, "end of stream reads as zero bytes");
}

#[test]
fn helper_thread_panics_become_errors() {
    use crate::pkg::credentials::{onHelperThread, HttpResp};
    let ok = || HttpResp { status: 204, headers: vec![], body: vec![] };
    assert_eq!(onHelperThread(Box::new(move || Ok(ok()))).unwrap().status, 204);
    let e = onHelperThread(Box::new(|| panic!("static message"))).unwrap_err();
    assert!(e.to_string().contains("helper thread panicked: static message"), "{}", e);
    let seven = std::hint::black_box(7);
    let e = onHelperThread(Box::new(move || panic!("formatted {}", seven))).unwrap_err();
    assert!(e.to_string().contains("formatted 7"), "{}", e);
    let e = onHelperThread(Box::new(|| std::panic::panic_any(42u8))).unwrap_err();
    assert!(e.to_string().contains("non-string panic payload"), "{}", e);
    assert_eq!(onHelperThread(Box::new(|| Err(anyhow::anyhow!("job error")))).unwrap_err().to_string(), "job error");
}

#[test]
fn pax_records_cover_long_names_and_huge_entries() {
    let own = vec![("k".to_string(), "v".to_string())];
    assert_eq!(paxRecordsFor("short", 1, &own), own);
    assert!(paxRecordsFor("short", 1, &[]).is_empty());
    let long = "n".repeat(101);
    assert_eq!(paxRecordsFor(&long, 1, &[]), vec![("path".to_string(), long.clone())]);
    let huge = paxRecordsFor("short", 1 << 33, &[]);
    assert_eq!(huge, vec![("size".to_string(), (1u64 << 33).to_string())]);
    assert_eq!(paxRecordsFor("short", (1 << 33) - 1, &[]).len(), 0);
}

#[test]
fn error_responses_for_statuses_outside_the_http_range() {
    let c = inner("example.com", false, "us-east-1", BucketLookupPath);
    let e = c.respToError(42, &reqwest::header::HeaderMap::new(), b"", "bkt", "");
    assert_eq!((e.Code.as_str(), e.Message.as_str(), e.StatusCode, e.BucketName.as_str()), ("42", "42", 42, "bkt"));
    // a valid status without a canonical reason keeps the bare number in front
    let e = c.respToError(299, &reqwest::header::HeaderMap::new(), b"", "bkt", "");
    assert_eq!(e.Code, "299");
}
