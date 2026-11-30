use s3lite_s3client as s3c;
use crate::cmd::{
    AppState, HostPorts, ReplState, SpeedTestOpts,
};
use anyhow::Result;
use std::sync::Arc;
use s3lite_types::domain::types::PeerError;
use std::io::Read;
use s3lite_ctx::Ctx;
use s3lite_s3client::pkg::credentials;
use s3lite_kernel::domain::kernel::randreader;
use crate::cmd::lowered::cmd_perf_tests_speed_test_result::speed_test_result::SpeedTestResult;
use crate::cmd::lowered::cmd_perf_tests_speed_test_result::speed_test_run::SpeedTestRun;

pub fn new_random_reader(size: usize) -> Box<dyn Read + Send> {
    Box::new(randreader::new().take(size as u64))
}

/// The client that drives a speed test: the server's own, or a signed one when root access is not permitted.
pub fn speed_test_client(cfg: HostPorts<'_>, repl: &ReplState, rt: HostPorts<'_>, opts: &SpeedTestOpts) -> Result<Arc<s3c::Client>> {
    if cfg.api.snapshot().permit_root_access() {
        return rt.options.srv_client().ok_or_else(|| PeerError::ServerNotInitialized.into());
    }
    let mut region = cfg.site.snapshot().region();
    if region.is_empty() {
        region = "us-east-1".to_string();
    }
    Ok(Arc::new(s3c::new(
        &rt.node.local_node_name(),
        &s3c::Options {
            creds: credentials::new_static_v4(&opts.creds.access_key, &opts.creds.secret_key, &opts.creds.session_token),
            secure: rt.node.is_tls(),
            transport: repl.remote_target_transport.read().clone(),
            region,
            max_retries: s3c::NO_RETRIES,
            ..Default::default()
        },
    )?))
}

// Runs the speedtest on local s3.lite process.
pub async fn self_speed_test(app: &AppState, ctx: &Ctx, opts: SpeedTestOpts) -> Result<SpeedTestResult> {
    if app.infra.object_layer().is_none() {
        return Err(PeerError::ServerNotInitialized.into());
    }
    let run = Arc::new(SpeedTestRun::new(opts));
    if run.objects_per_worker.is_empty() {
        return Ok(run.result());
    }
    let client = speed_test_client(app.host_ports(), &app.repl, app.host_ports(), &run.opts)?;
    let duration = run.opts.duration;

    let uploads_ctx = ctx.with_timeout(duration);
    run.run_uploads(&uploads_ctx, &client).await;
    // We already saw write failures, no need to proceed into read's
    if !run.failure.lock().is_empty() {
        uploads_ctx.cancel();
        return Ok(run.result());
    }

    let downloads_ctx = ctx.with_timeout(duration);
    run.run_downloads(&downloads_ctx, &client).await;
    uploads_ctx.cancel();
    downloads_ctx.cancel();
    Ok(run.result())
}

#[cfg(test)]
#[path = "random_speed_tests.rs"]
mod random_speed_tests;

#[cfg(test)]
#[path = "self_speed_test_tests.rs"]
mod self_speed_test_tests;
