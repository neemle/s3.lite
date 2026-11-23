//! PORT OF go-src/cmd/batch-retry.go (225 lines)
#![warn(unused_must_use)]
use anyhow::{Result, anyhow};
use crate::batch_authz::{
    BatchJobSubmitter, BatchJobSubmitterPtr, is_batch_job_authz_error,
    new_batch_job_submitter_with,
};
use crate::batch_handlers::{BatchJobPool, BatchJobRequest};
use crate::batch_job_info::BatchJobInfo;
use crate::batch_ports::BatchSlots;
use s3lite_config::internal::config::api;
use s3lite_ports::hubs::iam::IamLifecycle;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_request_auth::validate_admin_signature_with;
use s3lite_scanner::data_usage_cache::DataUsageCacheIO;
use s3lite_service_core::cmd::{AppState, AuthCtx, BucketMetadataStore, ErrorCodeMapExt, iam};
use s3lite_service_core::cmd::auth_types::ReqHead;
use s3lite_service_core::cmd::condition_values::get_condition_values;
use s3lite_service_core::cmd::hub_ports::TierConfigEditing;
use s3lite_types::cmd::is_err_bucket_not_found;
use s3lite_types::prelude::Error;
use s3lite_types::reloc::api_errors::{
    APIError, ERROR_CODES, ERR_ACCESS_DENIED, ERR_NONE, ERR_SERVER_NOT_INITIALIZED, http_status,
};
use std::sync::Arc;
use std::time::Duration;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_ctx::Ctx;
use std::time::Instant;
use crate::internal::auth;
use crate::pkg::policy;

// An unavailable dependency is not an authorization decision. It stops the
// current attempt without turning an outage into either an allow or a denial.
#[derive(Debug)]
pub struct BatchJobUnavailableError {
    pub reason: String,
    pub err: Error,
}

impl BatchJobUnavailableError {
    pub fn error(&self) -> String {
        format!("{}: {}", self.reason, self.err)
    }
}

impl std::fmt::Display for BatchJobUnavailableError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.error())
    }
}

impl std::error::Error for BatchJobUnavailableError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.err.as_ref())
    }
}

pub fn batch_unavailable(reason: &str, err: Option<Error>) -> Option<Error> {
    let err = err?;
    if is_batch_job_unavailable(&err) {
        return Some(err);
    }
    Some(BatchJobUnavailableError { reason: reason.to_string(), err: err }.into())
}

pub fn is_batch_job_unavailable(err: &Error) -> bool {
    // errors.As(err, &e)
    s3lite_errkit::find::<_, BatchJobUnavailableError>(err).is_some()
}

pub fn is_batch_job_stopped(err: &Error) -> bool {
    is_batch_job_authz_error(err) || is_batch_job_unavailable(err)
}

pub fn batch_listing_error(err: Error) -> Option<Error> {
    if is_err_bucket_not_found(&err) {
        return Some(err);
    }
    batch_unavailable("object listing unavailable", Some(err))
}

/// Who a batch job acts as: the submitter, evaluated against the state the job runs on.
#[derive(Clone, Copy)]
pub struct BatchActor<'a> {
    pub app: &'static AppState,
    pub sub: &'a BatchJobSubmitter,
}

/// The run a job state is saved for: its context, the object layer and the job request.
#[derive(Clone, Copy)]
pub struct BatchRun<'a> {
    pub ctx: &'a Ctx,
    pub api: &'a dyn ObjectLayer,
    pub job: &'a BatchJobRequest,
}

impl BatchJobInfo {
    pub fn pause(&mut self, err: &Error) {
        let _g = self.mu.write();
        // A concurrent explicit denial wins over a transient worker error.
        if !self.failure_reason.is_empty() {
            return;
        }
        self.complete = false;
        self.failed = false;
        self.paused_reason = err.to_string();
    }

    pub async fn save_paused(&mut self, app: &AppState, run: BatchRun<'_>, err: Error) -> Result<()> {
        let BatchRun { ctx, api, job } = run;
        self.pause(&err);
        app.batch.job_metrics().save(&job.id, self);
        let save_ctx = ctx.without_cancel().with_timeout(Duration::from_secs(30));
        let save_err = self.update_after(&save_ctx, api, Duration::from_secs(0), job).await;
        save_ctx.cancel();
        if let Err(save_err) = save_err {
            // errors.Join(err, saveErr)
            let joined = anyhow!("{err}\n{save_err}");
            return Err(batch_unavailable("saving paused job", Some(joined)).unwrap());
        }
        Err(err)
    }
}

// Authenticate the HTTP request normally, but keep dependency errors through
// the authorization step so submission returns 503, not a permanent 403.
pub async fn validate_batch_job_admin_req(app: &'static AppState, ctx: &Ctx, head: &ReqHead) -> std::result::Result<(Arc<dyn ObjectLayer>, auth::Credentials), APIError> {
    let Some(api) = app.infra.object_layer().filter(|_| app.notify.notification_sys.is_some() && batch_iam_ready(&app.iam)) else {
        return Err(ERROR_CODES.to_api_err(ERR_SERVER_NOT_INITIALIZED));
    };
    let (cred, owner, code) = validate_admin_signature_with(&AuthCtx::of(app), ctx, head, "").await;
    if code != ERR_NONE {
        return Err(ERROR_CODES.to_api_err(code));
    }
    if let Err(error) = authorize_batch_start(app, ctx, head, &cred, owner).await {
        return Err(if is_batch_job_unavailable(&error) { batch_service_unavailable(&error) } else { ERROR_CODES.to_api_err_with_err(ERR_ACCESS_DENIED, Some(&error)) });
    }
    Ok((api, cred))
}

/// Whether the credentials may start batch jobs at all.
async fn authorize_batch_start(app: &'static AppState, ctx: &Ctx, head: &ReqHead, cred: &auth::Credentials, owner: bool) -> Result<()> {
    let submitter = new_batch_job_submitter_with(&AuthCtx::of(app), cred)?;
    let principal = Some(submitter).principal(AuthCtx::of(app), ctx).await?;
    let args = policy::Args {
        account_name: cred.access_key.clone(),
        groups: cred.groups.clone(),
        action: policy::Action::from(policy::START_BATCH_JOB_ACTION),
        condition_values: get_condition_values(&app.iam, head, "", cred),
        is_owner: owner,
        claims: principal.claims.clone(),
        ..Default::default()
    };
    principal.authorize_args(args, None).await
}

// One owner record spans queued, running and paused attempts. The request
// pointer is the generation token. Canceled records fence stale requests until
// shutdown. Terminal records fence discovery until the startup scan finishes,
// including jobs submitted and terminated while the scan was unavailable.
#[derive(Clone, Default)]
pub struct BatchJobOwner {
    pub req: Option<Arc<BatchJobRequest>>,
    pub state: String,
    pub retries: u32,
    pub due: Option<Instant>,
}

impl BatchJobPool {
    pub fn begin_job(&self, job: &Arc<BatchJobRequest>) -> bool {
        let mut st = self.jmu.lock();
        let Some(owner) = st.job_owners.get_mut(&job.id) else {
            return false;
        };
        let same = match &owner.req {
            Some(request) => Arc::ptr_eq(request, job),
            None => false,
        };
        if !same || owner.state != "queued" || job.ctx.err().is_some() {
            return false;
        }
        owner.state = "running".to_string();
        true
    }

    pub fn finish_job(&self, job: &Arc<BatchJobRequest>, err: Option<&Error>) {
        let mut st = self.jmu.lock();
        let discovery_done = st.discovery_done;
        let Some(owner) = st.job_owners.get_mut(&job.id) else { return };
        let same = match &owner.req {
            Some(request) => Arc::ptr_eq(request, job),
            None => false,
        };
        if !same || owner.state != "running" {
            return;
        }
        if err.is_some_and(is_batch_job_unavailable) && job.ctx.err().is_none() {
            owner.due = Some(Instant::now() + batch_job_retry_delay(owner.retries));
            owner.retries += 1;
            owner.state = "paused".to_string();
            return;
        }
        job.ctx.cancel();
        if discovery_done {
            st.job_owners.remove(&job.id);
        } else {
            st.job_owners.insert(job.id.clone(), BatchJobOwner { state: "terminal".to_string(), ..Default::default() });
        }
    }

    // After the only startup discovery has returned, no loaded manifest remains
    // to re-admit a terminal job. Release its marker, but keep queued, running,
    // paused and canceled ownership intact. New submissions use new job IDs.
    pub fn finish_discovery(&self) {
        let mut st = self.jmu.lock();
        st.discovery_done = true;
        st.job_owners.retain(|_id, owner| owner.state != "terminal");
    }
}

pub fn batch_job_retry_delay(retries: u32) -> Duration {
    let delay = Duration::from_secs(30) * (1u32 << std::cmp::min(retries, 4));
    delay / 2 + delay.mul_f64(rand::random::<f64>())
}

impl BatchJobPool {
    // retryDue holds the ownership lock across the nonblocking handoff. A fast
    // worker cannot replace a pause while the scheduler removes the old pause.
    pub fn retry_due(&self, now: Instant) {
        let mut st = self.jmu.lock();
        if self.ctx.err().is_some() {
            return;
        }
        for (_, owner) in st.job_owners.iter_mut() {
            if owner.state != "paused" || now < owner.due.unwrap_or(now) || owner.req.as_ref().unwrap().ctx.err().is_some() {
                continue;
            }
            // select { case j.jobCh <- o.req: ... default: }
            if let Ok(()) = self.job_ch.try_send(owner.req.clone().unwrap()) {
                owner.state = "queued".to_string();
            }
        }
    }

    pub(crate) async fn retry_loop(&self) {
        let mut ticker = tokio::time::interval(Duration::from_secs(1));
        loop {
            tokio::select! {
                _ = self.ctx.cancelled() => {
                    return;
                }
                now = ticker.tick() => {
                    self.retry_due(now.into_std());
                }
            }
        }
    }
}

pub fn batch_service_unavailable(err: &Error) -> APIError {
    APIError {
        code: "ServiceUnavailable".to_string(),
        description: err.to_string(),
        http_status_code: http_status(::http::StatusCode::SERVICE_UNAVAILABLE),
        ..Default::default()
    }
}

// initStore precedes the first successful cache load. During that interval a
// missing identity or policy is not a revocation decision, including for root.
pub fn batch_iam_ready(iam: &IamState) -> bool {
    iam.iam_sys.as_ref().is_some_and(|sys| sys.ready_for_decisions())
}
