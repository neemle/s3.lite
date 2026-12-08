use crate::{
    AppState, BatchAuthzRequest, BatchJobInfo, BatchJobInfoRef, BatchJobNotification,
    BatchJobPrefix, BatchJobRequest, BatchJobRetry, BucketOptions, NULL_VERSION_ID,
    ObjectLayer, ReplState, is_err_bucket_not_found,
};
use crate::batch_ports::BatchSlots;
use crate::prelude::Result;
use std::sync::Arc;
use bytes::Bytes;
use serde::{Deserialize, Serialize};
use anyhow::anyhow;
use std::time::Duration;
use s3lite_ctx::Ctx;
use crate::pkg::policy;
use crate::batch_expire::batch_job_expire_filter::BatchJobExpireFilter;
use crate::batch_expire::parse_tag::batch_load_and_authorize;
use crate::batch_expire::constants::{BATCH_EXPIRE_API_VERSION, MAX_BATCH_RULES};
use crate::batch_expire::expire_launch::ExpireLaunch;
use crate::batch_expire::expire_run::ExpireRun;
use crate::batch_expire::batch_expire_job_error::BatchExpireJobError;

// BatchJobExpire represents configuration parameters for a batch expiration
// job typically supplied in yaml form
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct BatchJobExpire {
    #[serde(skip)]
    pub line: i64,
    #[serde(skip)]
    pub col: i64,
    #[serde(rename = "apiVersion", default)]
    pub api_version: String,
    #[serde(rename = "bucket", default)]
    pub bucket: String,
    #[serde(rename = "prefix", default)]
    pub prefix: BatchJobPrefix,
    #[serde(rename = "notify", default)]
    pub notification_cfg: BatchJobNotification,
    #[serde(rename = "retry", default)]
    pub retry: BatchJobRetry,
    #[serde(rename = "rules", default)]
    pub rules: Vec<BatchJobExpireFilter>,
}

impl BatchJobExpire {
// Notify notifies notification endpoint if configured regarding job failure or success.
    pub async fn notify(&self, replication: &ReplState, ctx: &Ctx, body: Vec<u8>) -> Result<()> {
        if self.notification_cfg.endpoint.is_empty() {
            return Ok(());
        }

        // context.WithTimeout(ctx, 10*time.Second)
        let fut = async {
            let mut req = ::http::Request::post(self.notification_cfg.endpoint.as_str());
            if !self.notification_cfg.token.is_empty() {
                req = req.header("Authorization", self.notification_cfg.token.as_str());
            }

            let Some(transport) = replication.instance_transport() else {
                return Err(anyhow!("remote instance transport is not initialized"));
            };
            let response = transport.round_trip(req.body(Bytes::from(body))?).await?;

            if response.status() != ::http::StatusCode::OK {
                return Err(anyhow!("{}", response.status()));
            }

            Ok(())
        };
        tokio::select! {
            outcome = tokio::time::timeout(Duration::from_secs(10), fut) => {
                outcome.unwrap_or_else(|_| Err(anyhow!("context deadline exceeded")))
            }
            _ = ctx.cancelled() => Err(anyhow!("context canceled")),
        }
    }
}

impl BatchJobExpire {
pub fn tags_filtered(&self) -> bool {
        self.rules.iter().any(|rule| !rule.tags.is_empty())
    }

// expireAuthzRequests are the actions the job takes on one version: it reads
    // the version, and its tags when a rule filters by them, and deletes it.
    pub fn expire_authz_requests(&self, name: &str, version_id: &str, user_tags: &str) -> Vec<BatchAuthzRequest> {
        let version_id = if version_id.is_empty() { NULL_VERSION_ID.to_string() } else { version_id.to_string() };
        let request_for = |action: policy::Action| BatchAuthzRequest { action, bucket: self.bucket.clone(), object: name.to_string(), version_id: version_id.clone(), tags: user_tags.to_string(), ..Default::default() };
        let mut requests = vec![
            request_for(policy::GET_OBJECT_ACTION),
            request_for(policy::GET_OBJECT_VERSION_ACTION),
            request_for(policy::DELETE_OBJECT_ACTION),
            request_for(policy::DELETE_OBJECT_VERSION_ACTION),
        ];
        if self.tags_filtered() {
            requests.push(request_for(policy::GET_OBJECT_TAGGING_ACTION));
            requests.push(request_for(policy::GET_OBJECT_VERSION_TAGGING_ACTION));
        }
        requests
    }
}

impl BatchJobExpire {
// Start the batch expiration job, resumes if there was a pending job via "job.ID"
    pub async fn start(&self, ctx: &Ctx, api: Arc<dyn ObjectLayer>, job: &BatchJobRequest, app: &'static AppState) -> Result<()> {
        let mut info_box = Box::new(BatchJobInfo {
            job_id: job.id.clone(),
            job_type: job.type_().to_string(),
            start_time: job.started,
            ..Default::default()
        });
        // The reference shares *batchJobInfo between tasks (see batchJobInfoRef).
        let info = BatchJobInfoRef(&mut *info_box as *mut BatchJobInfo);
        if !batch_load_and_authorize(info, ctx, &*api, job, app).await? {
            return Ok(());
        }
        app.batch.job_metrics().save(&job.id, info.get());
        let run = Arc::new(ExpireRun::new(self, ExpireLaunch { ctx, api, job, app, info }).await?);
        let outcome = run.execute().await;
        run.ctx.cancel();
        outcome
    }
}

impl BatchJobExpire {
// Validate validates the job definition input
    // (the reference allows a nil receiver here; callers holding an Option should skip the call)
    pub async fn ensure_valid(&self, ctx: &Ctx, _job: &BatchJobRequest, object_layer: &dyn ObjectLayer) -> Result<()> {
        if self.api_version != BATCH_EXPIRE_API_VERSION {
            return Err(BatchExpireJobError::new("Unsupported batch expire API version").into());
        }
        if self.bucket.is_empty() {
            return Err(BatchExpireJobError::new("Bucket argument missing").into());
        }
        self.ensure_bucket_exists(ctx, object_layer).await?;
        if self.rules.len() > MAX_BATCH_RULES {
            return Err(BatchExpireJobError::new(format!("Too many rules. Batch expire job can't have more than {MAX_BATCH_RULES} rules")).into());
        }
        for rule in self.rules.iter() {
            rule.ensure_valid().map_err(|error| BatchExpireJobError::new(format!("Invalid batch expire rule: {error}")))?;
        }
        self.retry.ensure_valid().map_err(|error| BatchExpireJobError::new(format!("Invalid batch expire retry configuration: {error}")))?;
        Ok(())
    }

async fn ensure_bucket_exists(&self, ctx: &Ctx, object_layer: &dyn ObjectLayer) -> Result<()> {
        let Err(error) = object_layer.get_bucket_info(ctx, &self.bucket, BucketOptions::default()).await else {
            return Ok(());
        };
        if is_err_bucket_not_found(&error) {
            return Err(BatchExpireJobError::new("The specified source bucket does not exist").into());
        }
        Err(error)
    }
}

#[cfg(test)]
#[path = "batch_job_expire_tests.rs"]
mod batch_job_expire_tests;
