//! Less common client paths: early rejections, truncated bodies, unusual headers, idle health checks.
use crate::{ObjectUpload, PayloadChecksums, UploadRef};
use crate::tests::common::{client, client_with, constant, core, rd};
use super::fake::{Fake, Resp};
use super::memstore::MemS3;
use crate::{credentials, GetObjectOptions, Options, PutObjectOptions, to_error_response};
use tokio::io::AsyncReadExt;

#[tokio::test]
async fn trace_output_can_be_switched_on_through_the_environment() {
    let fake = constant(Resp::ok()).await;
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("S3LITE_S3CLIENT_TRACE", "1") };
    let bucket_exists = client(&fake).bucket_exists(&(), "bucket").await;
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::remove_var("S3LITE_S3CLIENT_TRACE") };
    assert!(bucket_exists.unwrap());
}

#[tokio::test]
async fn multipart_parts_carry_the_server_side_encryption_headers() {
    let s3 = MemS3::start().await;
    let test_client = client(&s3.fake);
    let data = vec![3u8; 11 * 1024 * 1024];
    let options = PutObjectOptions { part_size: 5 * 1024 * 1024, server_side_encryption: Some(crate::encrypt::new_sse()), ..Default::default() };
    test_client.put_object(&(), ObjectUpload::new("bucket", "big", rd(data.clone()), data.len() as i64), options).await.unwrap();
    let part = s3.fake.requests().into_iter().find(|request| request.query_value("partNumber") == Some("2")).unwrap();
    assert_eq!(part.header("x-amz-server-side-encryption"), Some("AES256"));
}

#[tokio::test]
async fn a_completed_upload_that_reports_an_error_document_is_a_failure() {
    let fake = Fake::start(|item| if item.has_query("uploads") { Resp::xml(200, "<InitiateMultipartUploadResult><UploadId>u1</UploadId></InitiateMultipartUploadResult>") } else { Resp::xml(200, "<Error><Code>InternalError</Code><Message>failed while completing</Message><RequestId>R</RequestId><HostId>H</HostId></Error>") }).await;
    let core = core(&fake);
    let error = core.complete_multipart_upload(&(), UploadRef::new("bucket", "o", "u1"), vec![], PutObjectOptions::default()).await.unwrap_err();
    let er = to_error_response(&error);
    assert_eq!((er.code.as_str(), er.message.as_str(), er.status_code, er.request_id.as_str(), er.host_id.as_str()), ("InternalError", "failed while completing", 200, "R", "H"));
}

#[tokio::test]
async fn a_single_put_of_unknown_size_through_the_low_level_api_reads_to_the_end() {
    let s3 = MemS3::start().await;
    let core = core(&s3.fake);
    let data = b"unknown length".to_vec();
    core.put_object(&(), ObjectUpload::new("bucket", "o", rd(data.clone()), -1), PayloadChecksums::new("", ""), PutObjectOptions::default()).await.unwrap();
    assert_eq!(s3.get("bucket/o").unwrap(), data);
}

#[tokio::test]
async fn a_stream_that_ends_exactly_on_a_chunk_boundary_before_the_announced_size_fails() {
    let s3 = MemS3::start().await;
    let test_client = client(&s3.fake);
    let error = test_client.put_object(&(), ObjectUpload::new("bucket", "o", rd(vec![1u8; 65536]), 100_000), PutObjectOptions::default()).await.unwrap_err();
    let er = to_error_response(&error);
    assert_eq!(er.code, "UnexpectedEOF");
    assert!(er.message.contains("Data read 65536 is not equal to the size 100000"), "{}", er.message);
    assert!(s3.get("bucket/o").is_none());
}

#[tokio::test]
async fn an_early_rejection_of_a_big_upload_ends_the_call() {
    let fake = Fake::start_early(Resp::error(403, "AccessDenied", "rejected before the body")).await;
    let test_client = client(&fake);
    let big = vec![9u8; 24 * 1024 * 1024];
    let test_error = test_client.put_object(&(), ObjectUpload::new("bucket", "o", rd(big), 15 * 1024 * 1024), PutObjectOptions::default()).await.unwrap_err();
    // either the response is seen first or the connection reset surfaces: the call must fail, not hang
    let _ = to_error_response(&test_error);
}

#[tokio::test]
async fn credentials_of_a_failing_provider_fail_streaming_calls_too() {
    struct Broken;
    impl credentials::Provider for Broken {
        fn retrieve(&self) -> anyhow::Result<credentials::Value> {
            Err(anyhow::anyhow!("no credentials"))
        }
        fn is_expired(&self) -> bool {
            true
        }
    }
    let s3 = MemS3::start().await;
    let test_client_with = client_with(&s3.fake, |options: &mut Options<()>| options.creds = credentials::new(Box::new(Broken)));
    let entry = test_client_with.put_object(&(), ObjectUpload::new("bucket", "o", rd(b"x".to_vec()), 1), PutObjectOptions::default()).await.unwrap_err();
    assert_eq!(entry.to_string(), "no credentials");
    let (_, entry) = test_client_with.stat_object_partial(&(), "bucket", "o", GetObjectOptions::default()).await;
    assert_eq!(entry.unwrap().to_string(), "no credentials");
    assert_eq!(s3.fake.count(), 0);
}

#[tokio::test]
async fn a_response_backed_object_that_failed_mid_body_reads_as_ended_afterwards() {
    let truncated = constant(Resp { truncate: true, ..Resp::ok().header("Content-Length", "103").body(b"abc") }).await;
    let (mut obj, _, _) = core(&truncated).get_object(&(), "bucket", "o", GetObjectOptions::default()).await.unwrap();
    let mut all = Vec::new();
    assert!(obj.read_to_end(&mut all).await.is_err());
    assert_eq!(all, b"abc");
    // there is no client to refetch with: the handle reports the end of the stream
    let mut buffer = [0u8; 4];
    assert_eq!(obj.read(&mut buffer).await.unwrap(), 0);
}
