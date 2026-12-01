use super::*;
use ::http::{Method, Request, Response, StatusCode};
use bytes::Bytes;
use parking_lot::Mutex;
use s3lite_kernel::domain::kernel::roundtrip::{ReqBody, RoundTripper, body_reader, full_body};
use tokio::io::AsyncReadExt;

struct UploadPeer {
    stop: Ctx,
    reject: bool,
    uploads: Mutex<Vec<(String, usize)>>,
}

#[async_trait::async_trait]
impl RoundTripper for UploadPeer {
    async fn round_trip_streaming(&self, request: Request<ReqBody>) -> Result<Response<ReqBody>> {
        assert_eq!(request.method(), Method::PUT);
        let path = request.uri().path().to_owned();
        let mut body = Vec::new();
        body_reader(request.into_body()).read_to_end(&mut body).await?;
        self.uploads.lock().push((path, body.len()));
        if self.reject {
            return Ok(Response::builder()
                .status(StatusCode::FORBIDDEN)
                .body(full_body(Bytes::from_static(
                    b"<Error><Code>AccessDenied</Code><Message>benchmark upload denied</Message></Error>",
                )))?);
        }
        self.stop.cancel();
        Ok(Response::builder()
            .header("ETag", "\"benchmark-object\"")
            .body(full_body(Bytes::new()))?)
    }
}

fn client(transport: Arc<dyn RoundTripper>) -> Arc<s3c::Client> {
    Arc::new(
        s3c::new(
            "storage.example.test",
            s3c::Options {
                transport: Some(transport),
                region: "us-east-1".into(),
                bucket_lookup: s3c::BUCKET_LOOKUP_PATH,
                max_retries: s3c::NO_RETRIES,
                ..Default::default()
            },
        )
        .unwrap(),
    )
}

fn run() -> Arc<SpeedTestRun> {
    Arc::new(SpeedTestRun::new(SpeedTestOpts {
        concurrency: 1,
        bucket_name: "benchmark".into(),
        object_size: 128,
        ..Default::default()
    }))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_uploaded_benchmark_object_contributes_bytes_and_one_timing() {
    let run = run();
    let ctx = Ctx::background().child();
    let peer = Arc::new(UploadPeer {
        stop: ctx.clone(),
        reject: false,
        uploads: Mutex::new(Vec::new()),
    });
    run.run_uploads(&ctx, &client(peer.clone())).await;

    assert_eq!(
        *peer.uploads.lock(),
        [(format!("/benchmark/{}", run.object_name(0, 0)), 128)]
    );
    assert_eq!(run.objects_per_worker[0].load(Ordering::SeqCst), 1);
    let report = run.result();
    assert_eq!(report.uploads, 128);
    assert_eq!(report.upload_times.0.len(), 1);
    assert!(report.error.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_upload_ends_the_phase_and_contributes_no_bytes_or_timings() {
    let run = run();
    let ctx = Ctx::background().child();
    let peer = Arc::new(UploadPeer {
        stop: ctx.clone(),
        reject: true,
        uploads: Mutex::new(Vec::new()),
    });
    let target = client(peer.clone());
    run.run_uploads(&ctx, &target).await;
    assert!(ctx.is_cancelled());
    assert_eq!(peer.uploads.lock().len(), 1);
    assert_eq!(run.objects_per_worker[0].load(Ordering::SeqCst), 0);
    let report = run.result();
    assert_eq!(report.uploads, 0);
    assert!(report.upload_times.0.is_empty());
    assert!(report.error.contains("benchmark upload denied"));
}

#[tokio::test]
async fn a_worker_that_uploaded_nothing_before_the_phase_ended_has_no_downloads() {
    let run = run();
    let upload_ctx = Ctx::background().child();
    upload_ctx.cancel();
    let peer = Arc::new(UploadPeer {
        stop: upload_ctx.clone(),
        reject: false,
        uploads: Mutex::new(Vec::new()),
    });
    let target = client(peer.clone());
    run.run_uploads(&upload_ctx, &target).await;
    assert!(run.result().error.is_empty());
    run.run_downloads(&Ctx::background().child(), &target).await;
    assert_eq!(run.result().downloads, 0);
    assert!(peer.uploads.lock().is_empty());
}

#[test]
fn speed_test_failures_keep_the_first_error_and_ignore_phase_cancellation() {
    let run = run();
    let canceled = Ctx::background().child();
    canceled.cancel();
    run.fail(&canceled, &anyhow::anyhow!("request ended after the phase"));
    let in_progress = Ctx::background().child();
    run.fail(&in_progress, &s3lite_ctx::CtxError::Canceled.into());
    assert!(run.result().error.is_empty());

    let first = Ctx::background().child();
    let second = Ctx::background().child();
    run.fail(&first, &anyhow::anyhow!("first benchmark failure"));
    run.fail(&second, &anyhow::anyhow!("another worker failed"));
    assert!(first.is_cancelled() && second.is_cancelled());
    assert_eq!(run.result().error, "first benchmark failure");
}
