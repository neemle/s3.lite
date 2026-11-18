//! Less common client paths: early rejections, truncated bodies, unusual headers, idle health checks.
use s3lite_s3client::{ObjectUpload, PayloadChecksums, UploadRef};
use s3lite_time::Timestamp;
use crate::common::*;
use crate::fake::{Fake, Resp};
use crate::memstore::MemS3;
use s3lite_rt::io::ReadCloser;
use s3lite_s3client::{credentials, GetObjectOptions, ListObjectsOptions, MakeBucketOptions, Object, Options, PutObjectOptions, RemoveObjectsOptions, to_error_response};
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::sync::mpsc;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_idle_health_check_ticks_and_stops() {
    let fake = constant(Resp::ok()).await;
    let c = client(&fake);
    let stop = c.health_check(Duration::from_secs(1)).unwrap();
    tokio::time::sleep(Duration::from_millis(1300)).await;
    assert!(c.is_online(), "an online client is not probed");
    assert_eq!(fake.count(), 0);
    stop();
    assert!(!c.is_offline());
    tokio::time::sleep(Duration::from_millis(1300)).await;
    // the task noticed the stop flag at its next tick; a new check can be started
    let again = c.health_check(Duration::from_secs(1)).unwrap();
    again();
}

#[tokio::test]
async fn make_bucket_without_any_region_signs_for_the_default() {
    let fake = constant(Resp::ok()).await;
    let c = client_with(&fake, |o| o.region = String::new());
    c.make_bucket(&(), "my-bucket", MakeBucketOptions::default()).await.unwrap();
    let r = fake.last();
    assert!(r.body.is_empty());
    assert!(r.header("authorization").unwrap().contains("/us-east-1/s3/"));
}

#[tokio::test]
async fn trace_output_can_be_switched_on_through_the_environment() {
    let fake = constant(Resp::ok()).await;
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("S3LITE_S3CLIENT_TRACE", "1") };
    let r = client(&fake).bucket_exists(&(), "bucket").await;
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::remove_var("S3LITE_S3CLIENT_TRACE") };
    assert!(r.unwrap());
}

#[tokio::test]
async fn list_pages_without_continuation_data_stop_the_listing() {
    // v2: truncated but no token
    let v2 = constant(Resp::xml(200, "<ListBucketResult><IsTruncated>true</IsTruncated><Contents><Key>a</Key></Contents></ListBucketResult>")).await;
    let got = collect(client(&v2).list_objects(&(), "bucket", ListObjectsOptions::default())).await;
    assert_eq!(got.len(), 1);
    assert_eq!(v2.count(), 1);
    // v1: truncated, nothing to derive a marker from
    let v1 = constant(Resp::xml(200, "<ListBucketResult><IsTruncated>true</IsTruncated></ListBucketResult>")).await;
    let got = collect(client(&v1).list_objects(&(), "bucket", ListObjectsOptions { use_v1: true, ..Default::default() })).await;
    assert!(got.is_empty());
    assert_eq!(v1.count(), 1);
}

async fn collect(mut receiver: mpsc::Receiver<s3lite_s3client::ObjectInfo>) -> Vec<s3lite_s3client::ObjectInfo> {
    let mut out = Vec::new();
    while let Some(o) = receiver.recv().await {
        out.push(o);
    }
    out
}

#[tokio::test]
async fn owners_are_parsed_from_listings() {
    let xml = "<ListBucketResult><Contents><Key>a</Key><Owner><ID>oid</ID><DisplayName>Owner Name</DisplayName></Owner></Contents></ListBucketResult>";
    let fake = constant(Resp::xml(200, xml)).await;
    let got = collect(client(&fake).list_objects(&(), "bucket", ListObjectsOptions::default())).await;
    assert_eq!((got[0].owner.id.as_str(), got[0].owner.display_name.as_str()), ("oid", "Owner Name"));
}

#[tokio::test]
async fn remove_objects_stops_when_the_error_receiver_is_dropped() {
    let s3 = MemS3::start().await;
    let c = client(&s3.fake);
    let (sender, receiver) = mpsc::channel(8);
    for i in 0..4 {
        sender.send(s3lite_s3client::ObjectInfo { key: format!("fail-{i}"), ..Default::default() }).await.unwrap();
    }
    drop(sender);
    let mut errs = c.remove_objects(&(), "bucket", receiver, RemoveObjectsOptions::default());
    assert!(errs.recv().await.is_some());
    drop(errs);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(s3.fake.requests().iter().filter(|r| r.has_query("delete")).count(), 1, "the sender task gave up after the receiver was dropped");
}

#[tokio::test]
async fn multipart_parts_carry_the_server_side_encryption_headers() {
    let s3 = MemS3::start().await;
    let c = client(&s3.fake);
    let data = vec![3u8; 11 * 1024 * 1024];
    let options = PutObjectOptions { part_size: 5 * 1024 * 1024, server_side_encryption: Some(s3lite_s3client::encrypt::new_sse()), ..Default::default() };
    c.put_object(&(), ObjectUpload::new("bucket", "big", rd(data.clone()), data.len() as i64), options).await.unwrap();
    let part = s3.fake.requests().into_iter().find(|r| r.q("partNumber") == Some("2")).unwrap();
    assert_eq!(part.header("x-amz-server-side-encryption"), Some("AES256"));
}

#[tokio::test]
async fn a_completed_upload_that_reports_an_error_document_is_a_failure() {
    let fake = Fake::start(|r| if r.has_query("uploads") { Resp::xml(200, "<InitiateMultipartUploadResult><UploadId>u1</UploadId></InitiateMultipartUploadResult>") } else { Resp::xml(200, "<Error><Code>InternalError</Code><Message>failed while completing</Message><RequestId>R</RequestId><HostId>H</HostId></Error>") }).await;
    let core = core(&fake);
    let e = core.complete_multipart_upload(&(), UploadRef::new("bucket", "o", "u1"), vec![], PutObjectOptions::default()).await.unwrap_err();
    let er = to_error_response(&e);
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
async fn malformed_lifecycle_and_restore_headers_are_read_as_far_as_possible() {
    let fake = constant(
        Resp::ok()
            .header("Content-Length", "1")
            .header("x-amz-expiration", "expiry-date=\"Fri, 21 Dec 2012 00:00:00 GMT, rule-id=\"closed\"")
            .header("x-amz-restore", "ongoing-request=\"false\", expiry-date=\"unterminated"),
    )
    .await;
    let c = client(&fake);
    let i = c.stat_object(&(), "bucket", "o", GetObjectOptions::default()).await.unwrap();
    assert!(i.expiration.is_zero_time());
    assert_eq!(i.expiration_rule_id, "closed");
    let r = i.restore.unwrap();
    assert!(!r.ongoing_restore);
    // upload responses with an unterminated rule id and expiry date
    let up = constant(Resp::ok().header("x-amz-expiration", "expiry-date=\"nope\", rule-id=\"open")).await;
    let info = client(&up).put_object(&(), ObjectUpload::new("bucket", "o", rd(b"x".to_vec()), 1), PutObjectOptions::default()).await.unwrap();
    assert_eq!(info.expiration_rule_id, "");
    let no_end = constant(Resp::ok().header("x-amz-expiration", "expiry-date=\"Fri, 21 Dec 2012 00:00:00 GMT")).await;
    let info = client(&no_end).put_object(&(), ObjectUpload::new("bucket", "o", rd(b"x".to_vec()), 1), PutObjectOptions::default()).await.unwrap();
    assert!(info.expiration.is_zero_time());
}

trait ZeroTime {
    fn is_zero_time(&self) -> bool;
}

impl ZeroTime for Timestamp {
    fn is_zero_time(&self) -> bool {
        self.is_zero()
    }
}

#[tokio::test]
async fn a_stream_that_ends_exactly_on_a_chunk_boundary_before_the_announced_size_fails() {
    let s3 = MemS3::start().await;
    let c = client(&s3.fake);
    let e = c.put_object(&(), ObjectUpload::new("bucket", "o", rd(vec![1u8; 65536]), 100_000), PutObjectOptions::default()).await.unwrap_err();
    let er = to_error_response(&e);
    assert_eq!(er.code, "UnexpectedEOF");
    assert!(er.message.contains("Data read 65536 is not equal to the size 100000"), "{}", er.message);
    assert!(s3.get("bucket/o").is_none());
}

#[tokio::test]
async fn an_early_rejection_of_a_big_upload_ends_the_call() {
    let fake = Fake::start_early(Resp::error(403, "AccessDenied", "rejected before the body")).await;
    let c = client(&fake);
    let big = vec![9u8; 24 * 1024 * 1024];
    let e = c.put_object(&(), ObjectUpload::new("bucket", "o", rd(big), 15 * 1024 * 1024), PutObjectOptions::default()).await.unwrap_err();
    // either the response is seen first or the connection reset surfaces: the call must fail, not hang
    let _ = to_error_response(&e);
}

#[tokio::test]
async fn object_handle_without_a_client_is_an_empty_object() {
    let mut o = Object::default();
    let info = o.fetch_stat().await.unwrap();
    assert_eq!(info.size, 0);
    let mut buffer = [0u8; 4];
    assert_eq!(Object::read_into(&mut o, &mut buffer).await.unwrap(), 0);
    assert!(o.read_at_offset(&mut buffer, 0).await.is_err());
    assert_eq!(o.seek(0, 0).await.unwrap(), 0);
    assert!(o.seek(1, 0).await.is_err());
    o.close().unwrap();
}

#[tokio::test]
async fn reading_at_the_end_of_a_seekable_object_returns_eof_without_a_request() {
    let s3 = MemS3::start().await;
    s3.put("bucket/o", b"12345");
    let c = client(&s3.fake);
    let mut obj = c.get_object(&(), "bucket", "o", GetObjectOptions::default()).await.unwrap();
    assert_eq!(obj.seek(-0, 2).await.unwrap(), 5);
    let before = s3.fake.count();
    let mut buffer = [0u8; 4];
    assert_eq!(Object::read_into(&mut obj, &mut buffer).await.unwrap(), 0);
    assert_eq!(s3.fake.count(), before);
    // an empty buffer is satisfied immediately
    assert_eq!(tokio::io::AsyncReadExt::read(&mut obj, &mut []).await.unwrap(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn object_handles_implement_the_shared_reader_traits() {
    let s3 = MemS3::start().await;
    s3.put("bucket/o", b"abcdefghij");
    let c = client(&s3.fake);
    let mut object = c.get_object(&(), "bucket", "o", GetObjectOptions::default()).await.unwrap();
    let mut buffer = [0u8; 4];
    assert_eq!(object.read(&mut buffer).await.unwrap(), 4);
    assert_eq!(&buffer, b"abcd");
    // the sync view shares the cursor with its clones
    let n = ReadCloser::read_into(&object, &mut buffer).unwrap();
    assert_eq!(&buffer[..n], b"efgh");
    ReadCloser::close(&object).unwrap();
    assert!(ReadCloser::close(&object).is_err(), "closing twice is an error");
}

#[tokio::test]
async fn server_errors_and_truncated_bodies_surface_through_positional_and_sequential_reads() {
    let truncated = constant(Resp { truncate: true, ..Resp::ok().header("Content-Length", "103").body(b"abc") }).await;
    let c = client(&truncated);
    let object = c.get_object(&(), "bucket", "o", GetObjectOptions::default()).await.unwrap();
    let mut buffer = [0u8; 16];
    assert!(object.read_at_offset(&mut buffer, 0).await.is_err(), "the body ends before the announced length");
    let mut seq = c.get_object(&(), "bucket", "o", GetObjectOptions::default()).await.unwrap();
    let mut all = Vec::new();
    assert!(seq.read_to_end(&mut all).await.is_err());
    assert_eq!(all, b"abc", "the bytes before the failure were delivered");
    // ReadAt: errors other than InvalidRange are returned
    let denied = constant(Resp::error(403, "AccessDenied", "no")).await;
    let object = client(&denied).get_object(&(), "bucket", "o", GetObjectOptions::default()).await.unwrap();
    assert!(object.read_at_offset(&mut buffer, 0).await.is_err());
    // a success status without a body status (204) is not an object
    let no_content = constant(Resp::new(204)).await;
    let mut object = client(&no_content).get_object(&(), "bucket", "o", GetObjectOptions::default()).await.unwrap();
    let e = object.read(&mut buffer).await.unwrap_err();
    assert!(e.to_string().contains("204"), "{}", e);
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
    let c = client_with(&s3.fake, |o: &mut Options<()>| o.creds = credentials::new(Box::new(Broken)));
    let e = c.put_object(&(), ObjectUpload::new("bucket", "o", rd(b"x".to_vec()), 1), PutObjectOptions::default()).await.unwrap_err();
    assert_eq!(e.to_string(), "no credentials");
    let (_, e) = c.stat_object_partial(&(), "bucket", "o", GetObjectOptions::default()).await;
    assert_eq!(e.unwrap().to_string(), "no credentials");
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
    assert_eq!(Object::read_into(&mut obj, &mut buffer).await.unwrap(), 0);
}
