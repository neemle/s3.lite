//! What every call does when something goes wrong: the server refuses, an answer breaks off, a reader fails, a name is not valid,
//! the HTTP stack cannot be built or the transport of the caller fails.
use crate::tests::common::{AK, Rd, SK, boxed, client, client_with, constant, core, rd};
use super::fake::Resp;
use super::memstore::MemS3;
use crate::{to_error_response, ListV2Args, ObjectRef, ObjectUpload, PartUpload, PayloadChecksums, PutObjectOptions, UploadRef};
use s3lite_kernel::domain::kernel::roundtrip::{empty_body, full_body, ReqBody, RoundTripper};
use std::sync::Arc;

fn code_of(error: &anyhow::Error) -> String {
    to_error_response(error).code
}

/// Awaits the call and checks that it failed with the refusal of the server.
macro_rules! refused {
    ($call:expr) => {{
        let error = $call.await.expect_err(stringify!($call));
        assert_eq!(code_of(&error), "AccessDenied", "{}", stringify!($call));
    }};
}

#[tokio::test]
async fn a_server_that_refuses_fails_every_call_with_its_answer() {
    let fake = constant(Resp::error(403, "AccessDenied", "denied")).await;
    let (client, core) = (client(&fake), core(&fake));
    let tags = crate::tags::map_to_object_tags(&Default::default()).unwrap();
    refused!(client.list_buckets(&()));
    refused!(client.get_bucket_versioning(&(), "bucket"));
    refused!(client.get_object_lock_config(&(), "bucket"));
    refused!(client.get_object_tagging(&(), "bucket", "o", Default::default()));
    refused!(client.put_object_tagging(&(), ObjectRef::new("bucket", "o"), &tags, Default::default()));
    refused!(client.remove_object_tagging(&(), "bucket", "o", Default::default()));
    refused!(client.get_object_retention(&(), "bucket", "o", ""));
    refused!(client.remove_object(&(), "bucket", "o", Default::default()));
    refused!(core.list_objects_v2("bucket", ListV2Args::default()));
    refused!(core.copy_object(&(), ObjectRef::new("bucket", "a"), ObjectRef::new("bucket", "b"), Default::default()));
    refused!(core.new_multipart_upload(&(), "bucket", "o", Default::default()));
    refused!(core.put_object_part(&(), PartUpload::new(UploadRef::new("bucket", "o", "id"), 1, rd(vec![1; 3]), -1), Default::default()));
    refused!(core.put_object_part(&(), PartUpload::new(UploadRef::new("bucket", "o", "id"), 1, rd(vec![1; 3]), 3), Default::default()));
    refused!(core.complete_multipart_upload(&(), UploadRef::new("bucket", "o", "id"), Vec::new(), Default::default()));
    refused!(core.abort_multipart_upload(&(), "bucket", "o", "id"));
    refused!(core.get_object(&(), "bucket", "o", Default::default()));
}

#[tokio::test]
async fn an_answer_that_breaks_off_is_an_error_and_not_a_short_answer() {
    let fake = constant(Resp { truncate: true, ..Resp::ok().body(b"<ListAllMyBucketsResult><Buckets>") }).await;
    let error = client(&fake).list_buckets(&()).await.unwrap_err();
    assert_eq!(code_of(&error), "", "the break is no answer of the server: {error:#}");
    assert_eq!(fake.count(), 1, "the call is not repeated: the answer was a success");
}

#[tokio::test]
async fn names_that_are_not_valid_are_refused_before_a_request_goes_out() {
    let fake = constant(Resp::ok()).await;
    let core = core(&fake);
    let upload = |bucket: &'static str, object: &'static str| ObjectUpload::new(bucket, object, rd(Vec::new()), 0);
    let invalid_bucket = core.put_object(&(), upload("x", "o"), PayloadChecksums::default(), Default::default()).await.unwrap_err();
    assert_eq!(code_of(&invalid_bucket), "InvalidBucketName");
    let invalid_object = core.put_object(&(), upload("bucket", ""), PayloadChecksums::default(), Default::default()).await.unwrap_err();
    assert_eq!(code_of(&invalid_object), "NoSuchKey");
    assert_eq!(fake.count(), 0);
}

/// A reader that gives `healthy` bytes and then fails.
struct Broken {
    healthy: usize,
    sent: usize,
}

impl Broken {
    fn after(healthy: usize) -> Rd {
        boxed(Broken { healthy, sent: 0 })
    }
}

impl tokio::io::AsyncRead for Broken {
    fn poll_read(self: std::pin::Pin<&mut Self>, _cx: &mut std::task::Context<'_>, buffer: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        let this = self.get_mut();
        if this.sent >= this.healthy {
            return std::task::Poll::Ready(Err(std::io::Error::other("disk on fire")));
        }
        let count = buffer.remaining().min(this.healthy - this.sent);
        buffer.put_slice(&vec![1u8; count]);
        this.sent += count;
        std::task::Poll::Ready(Ok(()))
    }
}

#[tokio::test]
async fn a_reader_that_fails_ends_the_upload_at_every_place_that_reads() {
    let s3 = MemS3::start().await;
    let (client, core) = (client(&s3.fake), core(&s3.fake));
    // one request of unknown size is read to its end before it is sent
    let error = core.put_object(&(), ObjectUpload::new("bucket", "o", Broken::after(10), -1), PayloadChecksums::default(), Default::default()).await.unwrap_err();
    assert_eq!(error.to_string(), "disk on fire");
    let part = PartUpload::new(UploadRef::new("bucket", "o", "upload-1"), 1, Broken::after(10), -1);
    assert_eq!(core.put_object_part(&(), part, Default::default()).await.unwrap_err().to_string(), "disk on fire");
    // an upload of unknown size in parts of 100 bytes: the reader fails while it fills the second part
    let options = PutObjectOptions { part_size: 100, ..Default::default() };
    let error = client.put_object(&(), ObjectUpload::new("bucket", "o", Broken::after(150), -1), options).await.unwrap_err();
    assert_eq!(error.to_string(), "disk on fire");
    assert_eq!(s3.state.lock().unwrap().aborted.len(), 1, "the upload that was started is aborted");
}

#[tokio::test]
async fn an_upload_of_unknown_size_fails_with_its_last_part_and_with_its_completion() {
    let s3 = MemS3::start().await;
    let client = client(&s3.fake);
    let options = || PutObjectOptions { part_size: 100, ..Default::default() };
    // 150 bytes in parts of 100: the second part is the last one, the reader has ended with it
    s3.state.lock().unwrap().fail_part = Some(2);
    let error = client.put_object(&(), ObjectUpload::new("bucket", "o", rd(vec![1; 150]), -1), options()).await.unwrap_err();
    assert_eq!(code_of(&error), "InvalidPart");
    s3.state.lock().unwrap().fail_part = None;
    s3.state.lock().unwrap().fail_complete = true;
    let error = client.put_object(&(), ObjectUpload::new("bucket", "o", rd(vec![1; 150]), -1), options()).await.unwrap_err();
    assert_eq!(code_of(&error), "AccessDenied");
    assert_eq!(s3.state.lock().unwrap().aborted.len(), 2, "both uploads are aborted");
    assert!(s3.get("bucket/o").is_none());
}

#[tokio::test]
async fn an_upload_of_known_size_that_cannot_be_completed_is_aborted() {
    let s3 = MemS3::start().await;
    s3.state.lock().unwrap().fail_complete = true;
    let size = 5 * 1024 * 1024 + 1;
    let options = PutObjectOptions { part_size: 5 * 1024 * 1024, ..Default::default() };
    let error = client(&s3.fake).put_object(&(), ObjectUpload::new("bucket", "big", rd(vec![7; size]), size as i64), options).await.unwrap_err();
    assert_eq!(code_of(&error), "AccessDenied");
    assert_eq!(s3.state.lock().unwrap().aborted.len(), 1);
}

/// A transport that answers every request of an upload without a network: the id of the upload, the etag of a part, the end of the abort.
struct Counting;

#[async_trait::async_trait]
impl RoundTripper for Counting {
    async fn round_trip_streaming(&self, request: http::Request<ReqBody>) -> anyhow::Result<http::Response<ReqBody>> {
        let query = request.uri().query().unwrap_or("");
        let answer = match request.method().as_str() {
            "POST" if query.contains("uploads") => http::Response::new(full_body("<InitiateMultipartUploadResult><UploadId>id</UploadId></InitiateMultipartUploadResult>".into())),
            "PUT" => http::Response::builder().header("ETag", "\"etag\"").body(empty_body())?,
            _ => http::Response::builder().status(204).body(empty_body())?,
        };
        Ok(answer)
    }
}

#[tokio::test]
async fn an_upload_of_unknown_size_has_at_most_ten_thousand_parts() {
    let options = crate::Options::<Option<Arc<dyn RoundTripper>>> { creds: crate::credentials::new_static_v4(AK, SK, ""), region: "us-east-1".into(), transport: Some(Arc::new(Counting)), ..Default::default() };
    let client = crate::new("s3.example.test", options).unwrap();
    let upload = ObjectUpload::new("bucket", "o", rd(vec![1; 10_001]), -1);
    let error = client.put_object(&(), upload, PutObjectOptions { part_size: 1, ..Default::default() }).await.unwrap_err();
    assert_eq!(code_of(&error), "InvalidArgument");
    assert!(error.to_string().contains("Too many parts"), "{error:#}");
}

#[tokio::test]
async fn a_get_with_a_last_modified_that_is_no_date_is_an_error_of_the_answer() {
    let fake = constant(Resp::ok().header("Last-Modified", "yesterday").body(b"data")).await;
    let error = core(&fake).get_object(&(), "bucket", "o", Default::default()).await.err().expect("the headers cannot be understood");
    assert_eq!(code_of(&error), "InternalError");
    assert!(to_error_response(&error).message.contains("Last-Modified"), "{error:#}");
}

#[test]
fn tags_that_cannot_be_read_are_an_error() {
    struct Unreadable;
    impl std::io::Read for Unreadable {
        fn read(&mut self, _buffer: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("no bytes"))
        }
    }
    assert_eq!(crate::tags::parse_bucket_xml(Unreadable).unwrap_err().to_string(), "no bytes");
    assert_eq!(crate::tags::parse_object_xml(Unreadable).unwrap_err().to_string(), "no bytes");
}

#[test]
fn a_client_whose_http_stack_cannot_be_built_is_not_made() {
    let options = crate::ClientOptions::default();
    let error = crate::client::new_with("localhost:9000", options, Err(anyhow::anyhow!("no tls backend"))).unwrap_err();
    assert_eq!(error.to_string(), "no tls backend");
}

#[tokio::test]
async fn a_transport_that_fails_fails_the_call() {
    struct Down;
    #[async_trait::async_trait]
    impl RoundTripper for Down {
        async fn round_trip_streaming(&self, _request: http::Request<ReqBody>) -> anyhow::Result<http::Response<ReqBody>> {
            Err(anyhow::anyhow!("transport is down"))
        }
    }
    let options = crate::Options::<Option<Arc<dyn RoundTripper>>> { creds: crate::credentials::new_static_v4(AK, SK, ""), region: "us-east-1".into(), transport: Some(Arc::new(Down)), ..Default::default() };
    let client = crate::new("s3.example.test", options).unwrap();
    assert_eq!(client.bucket_exists(&(), "bucket").await.unwrap_err().to_string(), "transport is down");
}

/// Credentials that cannot be had.
struct NoCredentials;

impl crate::credentials::Provider for NoCredentials {
    fn retrieve(&self) -> anyhow::Result<crate::credentials::Value> {
        Err(anyhow::anyhow!("no credentials"))
    }

    fn is_expired(&self) -> bool {
        true
    }
}

#[tokio::test]
async fn a_bucket_whose_region_cannot_be_found_stops_a_streaming_upload() {
    // the location request says the bucket is not there: neither region nor upload follow
    let missing = Resp::error(404, "NoSuchBucket", "The specified bucket does not exist");
    let fake = constant(missing).await;
    let client = client_with(&fake, |options| options.region = String::new());
    let error = client.put_object(&(), ObjectUpload::new("bucket", "o", rd(vec![1; 10]), 10), Default::default()).await.unwrap_err();
    assert_eq!(code_of(&error), "NoSuchBucket");
    assert!(fake.requests().iter().all(|request| request.method == "GET"), "no upload went out");
    // credentials that fail are no reason to give up the region search: the default region is used, the signing fails
    let fake = constant(Resp::ok()).await;
    let client = client_with(&fake, |options| {
        options.region = String::new();
        options.creds = crate::credentials::new(Box::new(NoCredentials));
    });
    assert_eq!(client.bucket_exists(&(), "bucket").await.unwrap_err().to_string(), "no credentials");
    assert_eq!(fake.count(), 0);
}
