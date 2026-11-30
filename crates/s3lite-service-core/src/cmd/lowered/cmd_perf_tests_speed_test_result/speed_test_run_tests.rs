use super::*;
use ::http::{Method, Request, Response, StatusCode};
use bytes::Bytes;
use parking_lot::Mutex;
use s3lite_kernel::domain::kernel::roundtrip::{ReqBody, RoundTripper, async_reader_body, full_body};

struct DownloadPeer {
    paths: Mutex<Vec<String>>,
    missing_path: String,
    ctx: Ctx,
}

#[test]
fn speed_test_reports_nonpositive_worker_counts() {
    for concurrency in [-1, 0] {
        let run = SpeedTestRun::new(SpeedTestOpts { concurrency, ..Default::default() });

        assert_eq!(run.result().error, "benchmark concurrency must be positive");
        assert!(run.objects_per_worker.is_empty());
    }
}

#[test]
fn speed_test_reports_a_negative_object_size_before_uploading() {
    let run = SpeedTestRun::new(SpeedTestOpts { concurrency: 1, object_size: -1, ..Default::default() });

    assert_eq!(run.result().error, "benchmark object size must be nonnegative");
    assert!(run.objects_per_worker.is_empty());
}

#[async_trait::async_trait]
impl RoundTripper for DownloadPeer {
    async fn round_trip_streaming(&self, request: Request<ReqBody>) -> Result<Response<ReqBody>> {
        assert_eq!(request.method(), Method::GET);
        let path = request.uri().path();
        let mut paths = self.paths.lock();
        paths.push(path.to_owned());
        if paths.len() == 2 {
            self.ctx.cancel();
        }
        let response = if path == self.missing_path {
            Response::builder().status(StatusCode::NOT_FOUND).body(full_body(Bytes::from_static(
                b"<Error><Code>NoSuchKey</Code><Message>The specified key does not exist.</Message></Error>",
            )))?
        } else {
            Response::builder()
                .header("Content-Length", "4")
                .header("Last-Modified", "Tue, 02 Jan 2024 03:04:05 GMT")
                .header("ETag", "\"8d777f385d3dfec8815d20f7496026dc\"")
                .body(full_body(Bytes::from_static(b"data")))?
        };
        Ok(response)
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_missing_speed_test_object_does_not_hide_the_next_object() {
    let run = SpeedTestRun::new(SpeedTestOpts { bucket_name: "benchmark".into(), concurrency: 1, ..Default::default() });
    run.objects_per_worker[0].store(2, Ordering::SeqCst);
    let missing_path = format!("/benchmark/{}", run.object_name(0, 0));
    let next_path = format!("/benchmark/{}", run.object_name(0, 1));
    let ctx = Ctx::background().child();
    let peer = Arc::new(DownloadPeer {
        paths: Mutex::new(Vec::new()),
        missing_path: missing_path.clone(),
        ctx: ctx.clone(),
    });
    let client = s3c::new("storage.example.test", s3c::Options {
        transport: Some(peer.clone() as Arc<dyn RoundTripper>),
        region: "us-east-1".into(),
        bucket_lookup: s3c::BUCKET_LOOKUP_PATH,
        max_retries: s3c::NO_RETRIES,
        ..Default::default()
    }).unwrap();

    run.download_worker(&ctx, &s3c::Core { client }, s3c::GetObjectOptions::default(), 0).await;

    assert_eq!(*peer.paths.lock(), [missing_path, next_path]);
    let result = run.result();
    assert_eq!(result.downloads, 4);
    assert_eq!(result.download_times.0.len(), 1);
    assert_eq!(result.download_ttfb.0.len(), 1);
    assert!(result.error.is_empty());
}

struct InterruptedDownload;

#[async_trait::async_trait]
impl RoundTripper for InterruptedDownload {
    async fn round_trip_streaming(&self, request: Request<ReqBody>) -> Result<Response<ReqBody>> {
        assert_eq!(request.method(), Method::GET);
        let errors = [
            Ok(Bytes::from_static(b"da")),
            Err(std::io::Error::new(std::io::ErrorKind::ConnectionReset, "benchmark connection reset mid-body")),
        ];
        let partial = tokio_util::io::StreamReader::new(futures::stream::iter(errors));
        Ok(Response::builder()
            .header("Content-Length", "4")
            .header("Last-Modified", "Tue, 02 Jan 2024 03:04:05 GMT")
            .header("ETag", "\"8d777f385d3dfec8815d20f7496026dc\"")
            .body(async_reader_body(partial))?)
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_broken_download_does_not_contribute_partial_bytes_or_timings() {
    let run = SpeedTestRun::new(SpeedTestOpts { bucket_name: "benchmark".into(), concurrency: 1, ..Default::default() });
    run.objects_per_worker[0].store(1, Ordering::SeqCst);
    let ctx = Ctx::background().child();
    let client = s3c::new("storage.example.test", s3c::Options {
        transport: Some(Arc::new(InterruptedDownload) as Arc<dyn RoundTripper>),
        region: "us-east-1".into(),
        bucket_lookup: s3c::BUCKET_LOOKUP_PATH,
        max_retries: s3c::NO_RETRIES,
        ..Default::default()
    }).unwrap();

    run.download_worker(&ctx, &s3c::Core { client }, s3c::GetObjectOptions::default(), 0).await;

    let result = run.result();
    assert!(ctx.is_cancelled());
    assert!(result.error.contains("response body"), "{}", result.error);
    assert_eq!(result.downloads, 0);
    assert!(result.download_times.0.is_empty());
    assert!(result.download_ttfb.0.is_empty());
}
