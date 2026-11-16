//! PORT OF go-src/cmd/batch-retry.go (225 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use std::time::Instant;
use crate::internal::auth;
use crate::internal::http as xhttp;
use crate::pkg::policy;
use crate::vendor::net_http as http;
use crate::vendor::net_http::Request;

// An unavailable dependency is not an authorization decision. It stops the
// current attempt without turning an outage into either an allow or a denial.
#[derive(Debug)]
pub struct batchJobUnavailableError {
    pub reason: String,
    pub err: Error,
}

impl batchJobUnavailableError {
    pub fn Error(&self) -> String {
        format!("{}: {}", self.reason, self.err)
    }
    pub fn Unwrap(&self) -> &Error {
        &self.err
    }
}

impl std::fmt::Display for batchJobUnavailableError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.Error())
    }
}

impl std::error::Error for batchJobUnavailableError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.err.as_ref())
    }
}

pub fn batchUnavailable(reason: &str, err: Option<Error>) -> Option<Error> {
    let err = match err {
        None => return None,
        Some(err) => err,
    };
    if isBatchJobUnavailable(&err) {
        return Some(err);
    }
    Some(batchJobUnavailableError { reason: reason.to_string(), err: err }.into())
}

pub fn isBatchJobUnavailable(err: &Error) -> bool {
    // errors.As(err, &e)
    err.chain().any(|e| e.is::<batchJobUnavailableError>())
}

pub fn isBatchJobStopped(err: &Error) -> bool {
    isBatchJobAuthzError(err) || isBatchJobUnavailable(err)
}

pub fn batchListingError(err: Error) -> Option<Error> {
    if isErrBucketNotFound(&err) {
        return Some(err);
    }
    batchUnavailable("object listing unavailable", Some(err))
}

/// Who a batch job acts as: the submitter, evaluated against the state the job runs on.
#[derive(Clone, Copy)]
pub struct BatchActor<'a> {
    pub app: &'static AppState,
    pub sub: &'a batchJobSubmitter,
}

/// The run a job state is saved for: its context, the object layer and the job request.
#[derive(Clone, Copy)]
pub struct BatchRun<'a> {
    pub ctx: &'a Ctx,
    pub api: &'a dyn ObjectLayer,
    pub job: &'a BatchJobRequest,
}

impl batchJobInfo {
    pub fn pause(&mut self, err: &Error) {
        let _g = self.mu.write();
        // A concurrent explicit denial wins over a transient worker error.
        if self.FailureReason != "" {
            return;
        }
        self.Complete = false;
        self.Failed = false;
        self.PausedReason = err.to_string();
    }

    pub async fn savePaused(&mut self, app: &AppState, run: BatchRun<'_>, err: Error) -> Result<()> {
        let BatchRun { ctx, api, job } = run;
        self.pause(&err);
        app.batch.batch_jobs_metrics.save(&job.ID, self);
        let saveCtx = ctx.without_cancel().with_timeout(Duration::from_secs(30));
        let saveErr = self.updateAfter(&saveCtx, api, Duration::from_secs(0), job).await;
        saveCtx.cancel();
        if let Err(saveErr) = saveErr {
            // errors.Join(err, saveErr)
            let joined = anyhow!("{}\n{}", err, saveErr);
            return Err(batchUnavailable("saving paused job", Some(joined)).unwrap());
        }
        Err(err)
    }
}

// Authenticate the HTTP request normally, but keep dependency errors through
// the authorization step so submission returns 503, not a permanent 403.
pub async fn validateBatchJobAdminReq(app: &'static AppState, ctx: &Ctx, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) -> (Option<Arc<dyn ObjectLayer>>, auth::Credentials) {
    let api = newObjectLayerFn();
    if api.is_none() || app.notify.notification_sys.is_none() || !batchIAMReady(&app.iam) {
        writeErrorResponseJSON(ctx, w, errorCodes.ToAPIErr(ErrServerNotInitialized), &r.URL);
        return (None, auth::Credentials::default());
    }
    let (cred, owner, code) = validateAdminSignatureWith(&AuthCtx::of(app), ctx, r, "").await;
    if code != ErrNone {
        writeErrorResponseJSON(ctx, w, errorCodes.ToAPIErr(code), &r.URL);
        return (None, cred);
    }
    let mut err: Option<Error> = None;
    match newBatchJobSubmitterWith(&AuthCtx::of(app), &cred) {
        Err(e) => {
            err = Some(e);
        }
        Ok(submitter) => {
            match Some(submitter).principal(AuthCtx::of(app), ctx).await {
                Err(e) => {
                    err = Some(e);
                }
                Ok(principal) => {
                    if let Err(e) = principal.authorizeArgs(
                        policy::Args {
                            AccountName: cred.AccessKey.clone(),
                            Groups: cred.Groups.clone(),
                            Action: policy::Action::from(policy::StartBatchJobAction),
                            ConditionValues: getConditionValues(r, "", &cred),
                            IsOwner: owner,
                            Claims: principal.claims.clone(),
                            ..Default::default()
                        },
                        None,
                    ).await {
                        err = Some(e);
                    }
                }
            }
        }
    }
    if let Some(err) = err {
        let mut apiErr = errorCodes.ToAPIErrWithErr(ErrAccessDenied, Some(&err));
        if isBatchJobUnavailable(&err) {
            apiErr = batchServiceUnavailable(&err);
        }
        writeErrorResponseJSON(ctx, w, apiErr, &r.URL);
        return (None, cred);
    }
    (api, cred)
}

// One owner record spans queued, running and paused attempts. The request
// pointer is the generation token. Canceled records fence stale requests until
// shutdown. Terminal records fence discovery until the startup scan finishes,
// including jobs submitted and terminated while the scan was unavailable.
#[derive(Clone, Default)]
pub struct batchJobOwner {
    pub req: Option<Arc<BatchJobRequest>>,
    pub cancel: Option<Ctx>,
    pub state: String,
    pub retries: u32,
    pub due: Option<Instant>,
}

impl BatchJobPool {
    pub fn beginJob(&self, job: &Arc<BatchJobRequest>) -> bool {
        let mut st = self.jmu.lock();
        let o = match st.jobOwners.get_mut(&job.ID) {
            Some(o) => o,
            None => return false,
        };
        let same = match &o.req {
            Some(req) => Arc::ptr_eq(req, job),
            None => false,
        };
        if !same || o.state != "queued" || job.ctx.err().is_some() || self.ctx.err().is_some() {
            return false;
        }
        o.state = "running".to_string();
        true
    }

    pub fn finishJob(&self, job: &Arc<BatchJobRequest>, err: Option<&Error>) {
        let mut st = self.jmu.lock();
        let discoveryDone = st.discoveryDone;
        let o = match st.jobOwners.get_mut(&job.ID) {
            Some(o) => o,
            None => return,
        };
        let same = match &o.req {
            Some(req) => Arc::ptr_eq(req, job),
            None => false,
        };
        if !same || o.state != "running" {
            return;
        }
        if err.map_or(false, |e| isBatchJobUnavailable(e)) && job.ctx.err().is_none() && self.ctx.err().is_none() {
            o.due = Some(Instant::now() + batchJobRetryDelay(o.retries));
            o.retries += 1;
            o.state = "paused".to_string();
            return;
        }
        if let Some(cancel) = &o.cancel {
            cancel.cancel();
        }
        if discoveryDone {
            st.jobOwners.remove(&job.ID);
        } else {
            st.jobOwners.insert(job.ID.clone(), batchJobOwner { state: "terminal".to_string(), ..Default::default() });
        }
    }

    // After the only startup discovery has returned, no loaded manifest remains
    // to re-admit a terminal job. Release its marker, but keep queued, running,
    // paused and canceled ownership intact. New submissions use new job IDs.
    pub fn finishDiscovery(&self) {
        let mut st = self.jmu.lock();
        st.discoveryDone = true;
        st.jobOwners.retain(|_id, owner| owner.state != "terminal");
    }
}

pub fn batchJobRetryDelay(retries: u32) -> Duration {
    let delay = Duration::from_secs(30) * (1u32 << std::cmp::min(retries, 4));
    delay / 2 + delay.mul_f64(rand::random::<f64>())
}

impl BatchJobPool {
    // retryDue holds the ownership lock across the nonblocking handoff. A fast
    // worker cannot replace a pause while the scheduler removes the old pause.
    pub fn retryDue(&self, now: Instant) {
        let mut st = self.jmu.lock();
        if self.ctx.err().is_some() {
            return;
        }
        for (_, o) in st.jobOwners.iter_mut() {
            if o.state != "paused" || now < o.due.unwrap_or(now) || o.req.as_ref().unwrap().ctx.err().is_some() {
                continue;
            }
            // select { case j.jobCh <- o.req: ... default: }
            match self.jobCh.try_send(o.req.clone().unwrap()) {
                Ok(()) => {
                    o.state = "queued".to_string();
                }
                Err(_) => {}
            }
        }
    }

    pub async fn retryLoop(&self) {
        let mut ticker = tokio::time::interval(Duration::from_secs(1));
        loop {
            tokio::select! {
                _ = self.ctx.cancelled() => {
                    return;
                }
                now = ticker.tick() => {
                    self.retryDue(now.into_std());
                }
            }
        }
    }
}

pub fn batchServiceUnavailable(err: &Error) -> APIError {
    APIError {
        Code: "ServiceUnavailable".to_string(),
        Description: err.to_string(),
        HTTPStatusCode: http::StatusServiceUnavailable,
        ..Default::default()
    }
}

// initStore precedes the first successful cache load. During that interval a
// missing identity or policy is not a revocation decision, including for root.
pub fn batchIAMReady(iam: &IamState) -> bool {
    let sys = match iam.iam_sys.as_ref() {
        None => return false,
        Some(sys) => sys,
    };
    let _g = sys.Lock();
    if sys.store.read().is_none() {
        return false;
    }
    // select { case <-sys.configLoaded: return true; default: return false }
    sys.configLoaded.is_cancelled()
}
