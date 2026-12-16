//! What the client reads from the headers of a reply and from a reply that refuses without an error document.
use crate::endpoint::{client, constant};
use s3lite_s3client::encrypt;
use s3lite_s3client::{
    GetObjectOptions, GetObjectTaggingOptions, ObjectInfo, PutObjectOptions, StatObjectOptions, to_error_response,
};
use s3lite_testkit::scripted_http::Resp;

fn with_headers(status: u16, headers: &[(&str, &str)]) -> Resp {
    headers
        .iter()
        .fold(Resp::new(status), |reply, (name, value)| reply.header(name, value))
}

async fn stat(reply: Resp) -> anyhow::Result<ObjectInfo> {
    let fake = constant(reply).await;
    client(&fake)
        .stat_object(&(), "photos", "one", StatObjectOptions::default())
        .await
}

async fn full_info() -> ObjectInfo {
    let reply = with_headers(
        200,
        &[
            ("Content-Length", "11"),
            ("ETag", "\"abc\""),
            ("x-amz-meta-owner", "ann"),
            ("x-amz-tagging", "area=a"),
            ("x-amz-tagging-count", "1"),
            (
                "x-amz-expiration",
                "expiry-date=\"Fri, 21 Dec 2012 00:00:00 GMT\", rule-id=\"r\"",
            ),
            ("x-amz-checksum-crc32", "c32"),
            ("x-amz-checksum-crc32c", "c32c"),
            ("x-amz-checksum-sha1", "s1"),
            ("x-amz-checksum-sha256", "s256"),
            ("x-amz-checksum-crc64nvme", "c64"),
            ("x-amz-delete-marker", "true"),
            ("x-s3lite-replication-ready", "true"),
        ],
    );
    stat(reply).await.expect("the object")
}

#[tokio::test(flavor = "multi_thread")]
async fn the_headers_of_an_object_fill_its_info() {
    let info = full_info().await;
    assert_eq!((info.size, info.e_tag.as_str()), (11, "abc"));
    assert_eq!(info.user_metadata.get("Owner").map(String::as_str), Some("ann"));
    assert_eq!(info.user_tags.get("area").map(String::as_str), Some("a"));
    assert_eq!((info.user_tag_count, info.expiration.timestamp()), (1, 1_356_048_000));
    assert!(info.is_delete_marker && info.replication_ready);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_copy_of_the_info_keeps_the_checksums_and_the_message() {
    let mut info = full_info().await;
    info.err = Some(anyhow::anyhow!("late"));
    let copy = info.clone();
    let sums = [
        copy.checksum_crc32,
        copy.checksum_crc32_c,
        copy.checksum_sha1,
        copy.checksum_sha256,
        copy.checksum_crc64_nvme,
    ];
    assert_eq!(sums, ["c32", "c32c", "s1", "s256", "c64"]);
    assert_eq!(copy.err.map(|error| error.to_string()), Some("late".into()));
}

#[tokio::test(flavor = "multi_thread")]
async fn every_form_of_a_date_is_read() {
    for date in [
        "Sun, 06 Nov 1994 08:49:37 GMT",
        "Sunday, 06-Nov-94 08:49:37 GMT",
        "Sun Nov  6 08:49:37 1994",
        "1994-11-06T08:49:37Z",
    ] {
        let info = stat(with_headers(200, &[("Last-Modified", date), ("Expires", date)]))
            .await
            .expect(date);
        assert_eq!(info.last_modified.timestamp(), 784_111_777, "{date}");
        assert_eq!(info.expires.timestamp(), 784_111_777, "{date}");
    }
    let refused = stat(with_headers(200, &[("Last-Modified", "yesterday")]))
        .await
        .unwrap_err();
    assert_eq!(to_error_response(&refused).code, "InternalError");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_status_without_a_document_names_the_error() {
    for (status, code, key) in [
        (404, "NoSuchKey", "one"),
        (403, "AccessDenied", "one"),
        (409, "Conflict", ""),
        (412, "PreconditionFailed", "one"),
        (405, "MethodNotAllowed", "one"),
        (418, "418 I'm a teapot", ""),
    ] {
        let error = stat(Resp::new(status)).await.unwrap_err();
        let response = to_error_response(&error);
        assert_eq!((response.code.as_str(), response.key.as_str()), (code, key), "{status}");
        assert_eq!(response.bucket_name, "photos", "{status}");
    }
}

async fn tagging_refusal(reply: Resp) -> s3lite_s3client::ErrorResponse {
    let fake = constant(reply).await;
    let error = client(&fake)
        .get_object_tagging(&(), "photos", "one", GetObjectTaggingOptions::default())
        .await
        .unwrap_err();
    to_error_response(&error)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_long_body_that_is_no_document_is_cut() {
    let response = tagging_refusal(Resp::new(400).body("x".repeat(3000).as_bytes())).await;
    assert_eq!(response.code, "400 Bad Request");
    assert_eq!(response.message.len(), 1027);
    assert!(response.message.ends_with("..."));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_headers_of_a_refusal_complete_it() {
    let reply = with_headers(
        400,
        &[
            ("x-s3lite-error-code", "InvalidRegion"),
            ("x-s3lite-error-desc", "\"wrong\""),
            ("x-amz-request-id", "request"),
            ("x-amz-id-2", "host"),
            ("x-amz-bucket-region", "eu-west-1"),
        ],
    );
    let response = tagging_refusal(reply).await;
    assert_eq!(
        (response.request_id.as_str(), response.host_id.as_str()),
        ("request", "host")
    );
    assert_eq!(response.message, "Region does not match, expecting region 'eu-west-1'.");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_encryption_of_a_request_is_sent_in_its_headers() {
    let fake = constant(Resp::ok()).await;
    let options = GetObjectOptions {
        server_side_encryption: Some(encrypt::new_ssec(&[7; 32]).expect("a key")),
        ..Default::default()
    };
    client(&fake)
        .stat_object(&(), "photos", "one", options)
        .await
        .expect("read");
    let sent = fake.last();
    assert_eq!(
        sent.header("x-amz-server-side-encryption-customer-algorithm"),
        Some("AES256")
    );
    assert!(sent.header("x-amz-server-side-encryption-customer-key-md5").is_some());
    assert!(encrypt::new_ssec(&[7; 31]).is_err());
}

async fn stored_with(encryption: encrypt::ServerSide) -> s3lite_testkit::scripted_http::Req {
    let fake = constant(Resp::ok()).await;
    let options = PutObjectOptions {
        server_side_encryption: Some(encryption),
        ..Default::default()
    };
    let upload = s3lite_s3client::ObjectUpload::new("photos", "one", std::io::Cursor::new(b"abc".to_vec()), 3);
    client(&fake).put_object(&(), upload, options).await.expect("stored");
    fake.last()
}

#[tokio::test(flavor = "multi_thread")]
async fn an_upload_names_the_keys_of_the_server_side_encryption() {
    let managed = stored_with(encrypt::new_sse()).await;
    assert_eq!(managed.header("x-amz-server-side-encryption"), Some("AES256"));
    let context = std::collections::HashMap::from([("b".to_string(), "2".to_string()), ("a".into(), "1".into())]);
    let kms = stored_with(encrypt::new_ssekms("key", Some(context))).await;
    assert_eq!(kms.header("x-amz-server-side-encryption"), Some("aws:kms"));
    assert_eq!(kms.header("x-amz-server-side-encryption-aws-kms-key-id"), Some("key"));
    assert_eq!(
        kms.header("x-amz-server-side-encryption-context"),
        Some("eyJhIjoiMSIsImIiOiIyIn0=")
    );
}
