//! Contract of the inbound crate through its public API: the health endpoints' paths, the legacy cross-domain policy, the
//! POST policy condition operators, the copy-part range rules (S3 UploadPartCopy) and the update release-time static.
#![allow(non_snake_case)]
use s3lite_api::cmd::*;

#[test]
fn health_endpoint_paths_are_the_documented_ones() {
    assert_eq!(healthCheckPath, "/health");
    assert_eq!(healthCheckClusterPath, "/cluster");
    assert_eq!(healthCheckClusterReadPath, "/cluster/read");
}

#[test]
fn the_cross_domain_policy_is_served_for_the_legacy_entity_only() {
    assert_eq!(crossDomainXMLEntity, "/crossdomain.xml");
    assert!(crossDomainXML.contains("<allow-access-from domain=\"*\""));
}

#[test]
fn post_policy_conditions_compare_by_operator() {
    assert!(checkPolicyCond(policyCondEqual, "bucket", "bucket"));
    assert!(!checkPolicyCond(policyCondEqual, "bucket", "Bucket"));
    assert!(checkPolicyCond(policyCondStartsWith, "photos/2024/a.jpg", "photos/"));
    assert!(!checkPolicyCond(policyCondStartsWith, "docs/a.txt", "photos/"));
    assert!(!checkPolicyCond("unknown-op", "a", "a"));
}

#[test]
fn copy_part_range_needs_explicit_first_and_last_bytes() {
    let spec = parseCopyPartRangeSpec("bytes=3-10").unwrap().unwrap();
    assert_eq!((spec.Start, spec.End), (3, 10));
    assert!(parseCopyPartRangeSpec("bytes=-5").is_err(), "suffix ranges are rejected");
    assert!(checkCopyPartRangeWithSize(Some(&spec), 11).is_ok());
    assert!(checkCopyPartRangeWithSize(Some(&spec), 10).is_err(), "last byte beyond the source object");
    assert!(checkCopyPartRangeWithSize(None, 0).is_ok(), "no range copies the whole source");
}

#[test]
fn the_release_time_is_unset_until_start_up_reads_it() {
    assert!(app().life.current_release_time.read().is_zero());
}

fn post_form_request(content_type: &str, body: &str) -> s3lite_api::vendor::net_http::Request {
    let mut r = s3lite_api::vendor::net_http::NewRequest("POST", "http://host/bucket", body.as_bytes().to_vec()).unwrap();
    if !content_type.is_empty() {
        r.Header.Set("Content-Type", content_type);
    }
    r
}

#[test]
fn post_form_reader_accepts_only_multipart_form_data_with_a_boundary() {
    assert!(multipartReader(&mut post_form_request("", "x")).is_err());
    assert!(multipartReader(&mut post_form_request("text/plain", "x")).is_err());
    assert!(multipartReader(&mut post_form_request("multipart/mixed; boundary=B", "x")).is_err());
    assert!(multipartReader(&mut post_form_request("multipart/form-data", "x")).is_err());
    assert!(multipartReader(&mut post_form_request("multipart/form-data; boundary=B", "x")).is_ok());
    assert!(multipartReader(&mut post_form_request("multipart/form-data; boundary=\"B B\"", "x")).is_ok());
}

#[tokio::test]
async fn post_form_reader_yields_the_fields_in_order_and_the_file_last() {
    let body = "preamble\r\n--XB\r\nContent-Disposition: form-data; name=\"key\"\r\n\r\nphotos/${filename}\r\n\
                --XB\r\nContent-Disposition: form-data; name=\"x-amz-meta-note\"\r\n\r\nline1\r\nline2\r\n\
                --XB\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a b.txt\"\r\n\
                Content-Type: text/plain\r\n\r\nhello\r\n--XB--\r\n";
    let mut mp = multipartReader(&mut post_form_request("multipart/form-data; boundary=XB", body)).unwrap();
    let mut seen: Vec<(String, String, String)> = Vec::new();
    while let Some(mut f) = mp.next_field().await.unwrap() {
        let (name, file) = (f.name().unwrap_or("").to_string(), f.file_name().unwrap_or("").to_string());
        let mut data = Vec::new();
        while let Some(chunk) = f.chunk().await.unwrap() {
            data.extend_from_slice(&chunk);
        }
        seen.push((name, file, String::from_utf8(data).unwrap()));
    }
    assert_eq!(seen[0], ("key".into(), "".into(), "photos/${filename}".into()));
    assert_eq!(seen[1], ("x-amz-meta-note".into(), "".into(), "line1\r\nline2".into()));
    assert_eq!(seen[2], ("file".into(), "a b.txt".into(), "hello".into()));
}

#[tokio::test]
async fn post_form_reader_reports_a_truncated_body() {
    let body = "--XB\r\nContent-Disposition: form-data; name=\"key\"\r\n\r\nvalue-without-end";
    let mut mp = multipartReader(&mut post_form_request("multipart/form-data; boundary=XB", body)).unwrap();
    let mut f = mp.next_field().await.unwrap().unwrap();
    let mut failed = false;
    loop {
        match f.chunk().await {
            Ok(Some(_)) => {}
            Ok(None) => break,
            Err(_) => {
                failed = true;
                break;
            }
        }
    }
    assert!(failed || mp.next_field().await.is_err(), "a body without the closing boundary must not look complete");
}
