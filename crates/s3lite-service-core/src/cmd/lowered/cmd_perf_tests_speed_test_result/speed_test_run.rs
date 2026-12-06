use s3lite_admin_types as admin_types;
use s3lite_s3client as s3c;
use s3lite_kernel::internal::ioutil as xioutil;
use crate::cmd::{
    GLOBAL_OBJECT_PERF_USER_METADATA, SPEED_TEST, SpeedTestOpts,
    context_canceled,
};
use anyhow::{Error, Result};
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use std::sync::Arc;
use std::collections::HashMap;
use s3lite_types::reloc::api_errors::http_status;
use s3lite_types::reloc::misc::must_get_uuid;
use std::io::Read;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;
use s3lite_ctx::Ctx;
use crate::cmd::lowered::cmd_perf_tests_speed_test_result::speed_test_result::SpeedTestResult;
use crate::cmd::lowered::cmd_perf_tests_speed_test_result::random_speed::new_random_reader;
use crate::cmd::lowered::cmd_perf_tests_speed_test_result::first_byte_recorder::FirstByteRecorder;

/// What the workers of one speed test share: the options, the object names, the counters and the first failure.
pub struct SpeedTestRun {
    pub opts: SpeedTestOpts,
    pub object_name_prefix: String,
    pub objects_per_worker: Vec<AtomicU64>,
    pub bytes_written: AtomicU64,
    pub bytes_read: AtomicU64,
    pub failure_once: std::sync::Once,
    pub failure: parking_lot::Mutex<String>,
    pub upload_times: parking_lot::Mutex<admin_types::TimeDurations>,
    pub download_times: parking_lot::Mutex<admin_types::TimeDurations>,
    pub download_ttfb: parking_lot::Mutex<admin_types::TimeDurations>,
}

impl SpeedTestRun {
    pub fn new(opts: SpeedTestOpts) -> SpeedTestRun {
        let mut worker_count = usize::try_from(opts.concurrency).unwrap_or_default();
        let failure = if worker_count == 0 {
            "benchmark concurrency must be positive".to_owned()
        } else if opts.object_size < 0 {
            worker_count = 0;
            "benchmark object size must be nonnegative".to_owned()
        } else {
            String::new()
        };
        SpeedTestRun {
            object_name_prefix: path_join(&[SPEED_TEST, &must_get_uuid()]),
            objects_per_worker: (0..worker_count).map(|_| AtomicU64::new(0)).collect(),
            opts,
            bytes_written: AtomicU64::new(0),
            bytes_read: AtomicU64::new(0),
            failure_once: std::sync::Once::new(),
            failure: parking_lot::Mutex::new(failure),
            upload_times: parking_lot::Mutex::new(admin_types::TimeDurations::default()),
            download_times: parking_lot::Mutex::new(admin_types::TimeDurations::default()),
            download_ttfb: parking_lot::Mutex::new(admin_types::TimeDurations::default()),
        }
    }

    /// Ends the phase; the first error that is not the phase's own end is the failure of the test.
    pub fn fail(&self, phase_ctx: &Ctx, error: &Error) {
        if !context_canceled(phase_ctx) && !s3lite_ctx::is_canceled(error) {
            self.failure_once.call_once(|| {
                *self.failure.lock() = error.to_string();
            });
        }
        phase_ctx.cancel();
    }

    pub fn object_name(&self, worker: usize, object_index: u64) -> String {
        path_join(&[&self.object_name_prefix, &format!("{worker}/{object_index}")])
    }

    pub async fn upload_worker(&self, ctx: &Ctx, client: &s3c::Client, put_options: s3c::PutObjectOptions, worker: usize) {
        loop {
            // Go's PutObject fails as soon as uploadsCtx's deadline passes; the Rust client does not abort a
            // request on its context, so the loop observes the deadline itself.
            if context_canceled(ctx) {
                return;
            }
            let started = Instant::now();
            let reader = new_random_reader(self.opts.object_size as usize);
            let object_name = self.object_name(worker, self.objects_per_worker[worker].load(Ordering::SeqCst));
            let uploaded = client.put_object(ctx, s3lite_s3client::ObjectUpload::new(&self.opts.bucket_name, &object_name, s3lite_rt::io::BlockingRead(reader), self.opts.object_size as i64), put_options.clone()).await;
            let info = match uploaded {
                Ok(info) => info,
                Err(error) => {
                    self.fail(ctx, &error);
                    return;
                }
            };
            let response = started.elapsed();
            self.bytes_written.fetch_add(info.size as u64, Ordering::SeqCst);
            self.objects_per_worker[worker].fetch_add(1, Ordering::SeqCst);
            self.upload_times.lock().push(response);
        }
    }

    pub async fn run_uploads(self: &Arc<Self>, ctx: &Ctx, client: &Arc<s3c::Client>) {
        let put_options = s3c::PutObjectOptions {
            // Bypass S3 API freeze
            user_metadata: HashMap::from([(GLOBAL_OBJECT_PERF_USER_METADATA.get().to_string(), "true".to_string())]),
            disable_content_sha256: !self.opts.enable_sha256,
            disable_multipart: !self.opts.enable_multipart,
            ..Default::default()
        };
        let workers: Vec<tokio::task::JoinHandle<()>> = (0..self.objects_per_worker.len())
            .map(|worker| {
                let (run, ctx, client, put_options) = (self.clone(), ctx.clone(), client.clone(), put_options.clone());
                tokio::spawn(async move { run.upload_worker(&ctx, &client, put_options, worker).await })
            })
            .collect();
        for worker in workers {
            let _ = worker.await;
        }
    }

    /// Reads one downloaded object to its end, noting how long that took and when its first byte arrived.
    pub fn drain_download(&self, object: impl Read + Send + 'static, started: Instant) -> Result<()> {
        let mut recorder = FirstByteRecorder { first_byte: None, source: Box::new(object) };
        let mut discard = xioutil::Discard;
        let copied = xioutil::copy(&mut discard, &mut recorder).map_err(Error::from)?;
        let response = started.elapsed();
        let first_byte_delay = recorder.first_byte.map_or_default(|first_byte| first_byte.duration_since(started)); // Go: fbr.t.Sub(t)
        // Only capture success criteria - do not
        // have to capture failed reads, truncated
        // reads etc.
        self.bytes_read.fetch_add(copied as u64, Ordering::SeqCst);
        self.download_times.lock().push(response);
        self.download_ttfb.lock().push(first_byte_delay);
        Ok(())
    }

    /// Starts the download of one object; none when it is gone, for the worker to go on with the next one.
    pub async fn open_download(&self, ctx: &Ctx, core: &s3c::Core, get_options: &s3c::GetObjectOptions, object_name: &str) -> Result<Option<Box<dyn Read + Send>>> {
        match core.get_object(ctx, &self.opts.bucket_name, object_name, get_options.clone()).await {
            Ok((object, _, _)) => Ok(Some(Box::new(object))),
            Err(error) => {
                let not_found = s3lite_errkit::find::<_, s3c::ErrorResponse>(&error).is_some_and(|response| response.status_code == http_status(::http::StatusCode::NOT_FOUND));
                if not_found { Ok(None) } else { Err(error) }
            }
        }
    }

    pub async fn download_worker(&self, ctx: &Ctx, core: &s3c::Core, get_options: s3c::GetObjectOptions, worker: usize) {
        let mut object_index: u64 = 0;
        if self.objects_per_worker[worker].load(Ordering::SeqCst) == 0 {
            return;
        }
        loop {
            // see the uploads loop: the Rust client does not abort GetObject on the context deadline
            if context_canceled(ctx) {
                return;
            }
            if self.objects_per_worker[worker].load(Ordering::SeqCst) == object_index {
                object_index = 0;
            }
            let started = Instant::now();
            let object = match self.open_download(ctx, core, &get_options, &self.object_name(worker, object_index)).await {
                Ok(Some(object)) => object,
                Ok(None) => {
                    object_index += 1;
                    continue;
                }
                Err(error) => {
                    self.fail(ctx, &error);
                    return;
                }
            };
            // r.Close() -- dropped with the recorder
            if let Err(error) = self.drain_download(object, started) {
                self.fail(ctx, &error);
                return;
            }
            object_index += 1;
        }
    }

    pub async fn run_downloads(self: &Arc<Self>, ctx: &Ctx, client: &Arc<s3c::Client>) {
        let mut get_options = s3c::GetObjectOptions::default();
        get_options.set(GLOBAL_OBJECT_PERF_USER_METADATA.get(), "true"); // Bypass S3 API freeze
        let core = Arc::new(s3c::Core { client: (**client).clone() });
        let workers: Vec<tokio::task::JoinHandle<()>> = (0..self.objects_per_worker.len())
            .map(|worker| {
                let (run, ctx, core, get_options) = (self.clone(), ctx.clone(), core.clone(), get_options.clone());
                tokio::spawn(async move { run.download_worker(&ctx, &core, get_options, worker).await })
            })
            .collect();
        for worker in workers {
            let _ = worker.await;
        }
    }

    pub fn result(&self) -> SpeedTestResult {
        SpeedTestResult {
            uploads: self.bytes_written.load(Ordering::SeqCst),
            downloads: self.bytes_read.load(Ordering::SeqCst),
            upload_times: self.upload_times.lock().clone(),
            download_times: self.download_times.lock().clone(),
            download_ttfb: self.download_ttfb.lock().clone(),
            error: self.failure.lock().clone(),
            ..Default::default()
        }
    }
}

#[cfg(test)]
#[path = "speed_test_run_tests.rs"]
mod speed_test_run_tests;

#[cfg(test)]
#[path = "speed_test_workers_tests.rs"]
mod speed_test_workers_tests;
