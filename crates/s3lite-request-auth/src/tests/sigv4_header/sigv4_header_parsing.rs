use super::*;

pub(super) fn head(pairs: &[(&str, &str)]) -> ReqHead {
    request_head(&Method::GET, "/bucket/object", pairs)
}

pub(super) fn request_head(method: &Method, target: &str, pairs: &[(&str, &str)]) -> ReqHead {
    let mut headers = HeaderMap::new();
    for (name, value) in pairs {
        headers.insert(HeaderName::from_bytes(name.as_bytes()).unwrap(), value.parse().unwrap());
    }
    ReqHead::new(method, &target.parse::<Uri>().unwrap(), &headers, "127.0.0.1:1", false)
}

const SIGNATURE: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

pub(super) fn authorization(algorithm: &str) -> String {
    format!("{algorithm} Credential=AKIAEXAMPLE/20240102/us-east-1/s3/aws4_request, SignedHeaders=host;x-amz-date, Signature={SIGNATURE}")
}

#[test]
fn an_authorization_header_is_parsed_or_refused_with_the_error_of_its_defect() {
    let ok = authorization(ALGORITHM);
    assert!(parse_authorization(&head(&[("authorization", &ok)])).is_ok());
    assert_eq!(parse_authorization(&head(&[])).err(), Some(ERR_ACCESS_DENIED));
    assert_eq!(parse_authorization(&head(&[("authorization", "AWS4-HMAC-SHA256 nonsense")])).err(), Some(ERR_AUTHORIZATION_HEADER_MALFORMED));
    let short_signature = authorization(ALGORITHM).replace(SIGNATURE, "abc");
    assert_eq!(parse_authorization(&head(&[("authorization", &short_signature)])).err(), Some(ERR_SIGNATURE_DOES_NOT_MATCH));
    let other_algorithm = authorization("AWS4-HMAC-SHA256A");
    assert_eq!(parse_authorization(&head(&[("authorization", &other_algorithm)])).err(), Some(ERR_SIGNATURE_VERSION_NOT_SUPPORTED));
}

#[test]
fn the_signed_headers_must_name_the_host_and_every_name_must_be_on_the_request() {
    let request = head(&[("host", "example.test"), ("x-amz-date", "20240102T000000Z")]);
    assert_eq!(signed_headers(&request, &["x-amz-date"]).err(), Some(ERR_UNSIGNED_HEADERS), "no host among the signed headers");
    assert_eq!(signed_headers(&request, &["host", "x-amz-meta-absent"]).err(), Some(ERR_UNSIGNED_HEADERS), "a signed header that is not on the request");
    assert_eq!(signed_headers(&request, &["host"]).err(), Some(ERR_UNSIGNED_HEADERS), "an x-amz header that is not signed");
    let pairs = signed_headers(&request, &["Host", "X-Amz-Date"]).unwrap();
    assert_eq!(pairs, vec![("host".to_string(), "example.test".to_string()), ("x-amz-date".to_string(), "20240102T000000Z".to_string())]);
}

#[test]
fn repeated_signed_header_values_are_preserved_in_request_order() {
    let mut headers = HeaderMap::new();
    headers.insert("host", "example.test".parse().unwrap());
    headers.append("x-amz-meta-tag", "first".parse().unwrap());
    headers.append("x-amz-meta-tag", "second".parse().unwrap());
    let request = ReqHead::new(&Method::GET, &"/bucket/object".parse::<Uri>().unwrap(), &headers, "127.0.0.1:1", false);
    assert_eq!(
        signed_headers(&request, &["host", "x-amz-meta-tag"]).unwrap(),
        vec![
            ("host".to_string(), "example.test".to_string()),
            ("x-amz-meta-tag".to_string(), "first".to_string()),
            ("x-amz-meta-tag".to_string(), "second".to_string()),
        ]
    );
}

#[test]
fn the_headers_the_server_loop_keeps_out_of_the_map_are_taken_from_the_head() {
    let mut request = head(&[]);
    request.host = "example.test:9000".to_string();
    request.content_length = 42;
    assert_eq!(header_values(&request, "host").unwrap(), vec!["example.test:9000".to_string()]);
    assert_eq!(header_values(&request, "expect").unwrap(), vec!["100-continue".to_string()]);
    assert_eq!(header_values(&request, "content-length").unwrap(), vec!["42".to_string()]);
    assert_eq!(header_values(&request, "x-amz-meta-absent").err(), Some(ERR_UNSIGNED_HEADERS));
}

/// `YYYYMMDD` and `YYYYMMDDTHHMMSSZ` of now (civil date from the days since the epoch, Hinnant's algorithm).
pub(super) fn now() -> (String, String) {
    let seconds = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    let (days, rest) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_part = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_part + 2) / 5 + 1;
    let month = if month_part < 10 { month_part + 3 } else { month_part - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    let date = format!("{year:04}{month:02}{day:02}");
    let stamp = format!("{date}T{:02}{:02}{:02}Z", rest / 3600, rest % 3600 / 60, rest % 60);
    (date, stamp)
}

#[test]
fn a_request_dated_now_passes_the_date_check() {
    let (date, stamp) = now();
    let scope = format!("AKIAEXAMPLE/{date}/us-east-1/s3/aws4_request");
    let credential = CredentialV4::parse(&scope).unwrap();
    assert_eq!(request_date(&head(&[("x-amz-date", &stamp)]), &credential).unwrap().fmt_iso8601().as_str(), stamp);
    assert_eq!(request_date(&head(&[("date", &stamp)]), &credential).unwrap().fmt_iso8601().as_str(), stamp, "Date is used when x-amz-date is absent");
}

#[test]
fn the_date_of_a_request_must_be_there_well_formed_and_the_date_of_the_scope() {
    let credential = CredentialV4::parse("AKIAEXAMPLE/20240102/us-east-1/s3/aws4_request").unwrap();
    assert_eq!(request_date(&head(&[]), &credential).err(), Some(ERR_MISSING_DATE_HEADER));
    assert_eq!(request_date(&head(&[("x-amz-date", "yesterday")]), &credential).err(), Some(ERR_MALFORMED_DATE));
    assert_eq!(request_date(&head(&[("x-amz-date", "20240103T000000Z")]), &credential).err(), Some(ERR_SIGNATURE_DOES_NOT_MATCH));
    assert_eq!(request_date(&head(&[("x-amz-date", "20240102T000000Z")]), &credential).err(), Some(s3lite_types::reloc::api_errors::ERR_REQUEST_TIME_TOO_SKEWED));
    // a time of the day that has the shape but is no time
    assert_eq!(request_date(&head(&[("x-amz-date", "20240102T990000Z")]), &credential).err(), Some(ERR_MALFORMED_DATE));
}

#[test]
fn strict_unit_scope_validation_checks_access_key_region_and_service() {
    let credential = CredentialV4::parse("AKIAIOSFODNN7EXAMPLE/20240102/us-east-1/s3/aws4_request").unwrap();
    assert!(check_scope(&credential, Scope { service: "s3", region: "us-east-1" }).is_ok());
    assert!(check_scope(&credential, Scope { service: "s3", region: "" }).is_ok(), "an unconfigured site region accepts any signed region");
    assert_eq!(check_scope(&credential, Scope { service: "s3", region: "eu-west-1" }).err(), Some(ERR_AUTHORIZATION_HEADER_MALFORMED));
    assert_eq!(check_scope(&credential, Scope { service: "sts", region: "us-east-1" }).err(), Some(ERR_INVALID_SERVICE_STS));

    let other_service = CredentialV4::parse("AKIAIOSFODNN7EXAMPLE/20240102/us-east-1/iam/aws4_request").unwrap();
    assert_eq!(check_scope(&other_service, Scope { service: "s3", region: "us-east-1" }).err(), Some(ERR_INVALID_SERVICE_S3));
    let bad_key = CredentialV4::parse("a/20240102/us-east-1/s3/aws4_request").unwrap();
    assert_eq!(check_scope(&bad_key, Scope { service: "s3", region: "us-east-1" }).err(), Some(ERR_INVALID_ACCESS_KEY_ID));
}
