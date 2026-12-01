use super::*;
use crate::cmd::memory_objects_tests::MemoryObjects;
use bytes::Bytes;
use parking_lot::Mutex;
use s3lite_kernel::domain::kernel::roundtrip::{ReqBody, RoundTripper, body_reader, full_body};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use tokio::io::AsyncReadExt;

struct DeniedUpload;

#[derive(Default)]
struct BenchmarkStorage {
    object: Mutex<Option<(String, Bytes)>>,
    downloads: AtomicUsize,
}

#[async_trait::async_trait]
impl RoundTripper for BenchmarkStorage {
    async fn round_trip_streaming(&self, request: ::http::Request<ReqBody>) -> Result<::http::Response<ReqBody>> {
        let path = request.uri().path().to_owned();
        assert!(path.contains("/speedtest/"));
        let auth = request.headers().get(::http::header::AUTHORIZATION).unwrap().to_str().unwrap();
        assert!(auth.contains("/eu-central-1/s3/aws4_request"), "{auth}");
        match *request.method() {
            ::http::Method::PUT if self.object.lock().is_none() => {
                let mut data = Vec::new();
                body_reader(request.into_body()).read_to_end(&mut data).await?;
                *self.object.lock() = Some((path, Bytes::from(data)));
                Ok(::http::Response::builder()
                    .header("ETag", "\"benchmark-object\"")
                    .body(full_body(Bytes::new()))?)
            }
            ::http::Method::GET if self.downloads.fetch_add(1, Ordering::SeqCst) == 0 => {
                let (stored_path, data) = self.object.lock().clone().unwrap();
                assert_eq!(path, stored_path);
                Ok(::http::Response::builder()
                    .header("Content-Length", data.len())
                    .header("Last-Modified", "Tue, 02 Jan 2024 03:04:05 GMT")
                    .header("ETag", "\"benchmark-object\"")
                    .body(full_body(data))?)
            }
            ::http::Method::PUT | ::http::Method::GET => {
                // The next request is still pending when the phase's one-second deadline expires.
                tokio::time::sleep(Duration::from_secs(1) + Duration::from_millis(20)).await;
                Err(s3lite_ctx::CtxError::Canceled.into())
            }
            _ => panic!("unexpected benchmark operation {}", request.method()),
        }
    }
}

#[async_trait::async_trait]
impl RoundTripper for DeniedUpload {
    async fn round_trip_streaming(&self, request: ::http::Request<ReqBody>) -> Result<::http::Response<ReqBody>> {
        assert_eq!(request.method(), ::http::Method::PUT);
        assert!(request.uri().path().contains("/speedtest/"));
        Ok(::http::Response::builder()
            .status(403)
            .body(full_body(Bytes::from_static(
                b"<Error><Code>AccessDenied</Code><Message>benchmark upload rejected</Message></Error>",
            )))?)
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_local_benchmark_reports_an_upload_failure_without_trying_downloads() {
    let app = AppState::new();
    app.infra
        .objects
        .svc_set(Some(Arc::new(MemoryObjects::new("benchmark"))));
    app.cells.cfg.api_config.mu.write().root_access = false;
    *app.cells.rt.local_node_name.write() = "storage.example.test:9000".into();
    app.repl.remote_target_transport.svc_set(Some(Arc::new(DeniedUpload)));
    let ctx = Ctx::background();
    let opts = SpeedTestOpts {
        concurrency: 1,
        object_size: 128,
        duration: std::time::Duration::from_secs(30),
        bucket_name: "benchmark".into(),
        ..Default::default()
    };
    let report = self_speed_test(&app, &ctx, opts).await.unwrap();
    assert!(report.error.contains("benchmark upload rejected"));
    assert_eq!((report.uploads, report.downloads), (0, 0));
    assert!(report.upload_times.0.is_empty() && report.download_times.0.is_empty());
}

#[tokio::test]
async fn the_local_benchmark_checks_backend_readiness_and_reports_invalid_input_before_creating_a_client() {
    let app = AppState::new();
    let ctx = Ctx::background();
    let opts = SpeedTestOpts {
        concurrency: 0,
        ..Default::default()
    };
    let error = self_speed_test(&app, &ctx, opts.clone()).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &PeerError::ServerNotInitialized));

    app.infra
        .objects
        .svc_set(Some(Arc::new(MemoryObjects::new("benchmark"))));
    let report = self_speed_test(&app, &ctx, opts).await.unwrap();
    assert_eq!(report.error, "benchmark concurrency must be positive");
    assert_eq!((report.uploads, report.downloads), (0, 0));

    app.cells.cfg.api_config.mu.write().root_access = true;
    let error = self_speed_test(&app, &ctx, SpeedTestOpts { concurrency: 1, ..Default::default() }).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &PeerError::ServerNotInitialized));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_local_benchmark_downloads_its_uploaded_object_and_reports_both_phases() {
    let app = AppState::new();
    app.infra.objects.svc_set(Some(Arc::new(MemoryObjects::new("benchmark"))));
    app.cells.cfg.api_config.mu.write().root_access = false;
    app.cells.cfg.site.write().region = "eu-central-1".into();
    *app.cells.rt.local_node_name.write() = "storage.example.test:9000".into();
    app.repl.remote_target_transport.svc_set(Some(Arc::new(BenchmarkStorage::default())));
    let opts = SpeedTestOpts {
        concurrency: 1,
        object_size: 128,
        duration: Duration::from_secs(1),
        bucket_name: "benchmark".into(),
        creds: crate::internal::auth::Credentials {
            access_key: "benchmark-user".into(),
            secret_key: "benchmark-test-password".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    let result = self_speed_test(&app, &Ctx::background(), opts).await.unwrap();
    assert!(result.error.is_empty(), "{result:?}");
    assert_eq!((result.uploads, result.downloads), (128, 128));
    assert_eq!(result.upload_times.0.len(), 1);
    assert_eq!(result.download_times.0.len(), 1);
    assert_eq!(result.download_ttfb.0.len(), 1);
}
