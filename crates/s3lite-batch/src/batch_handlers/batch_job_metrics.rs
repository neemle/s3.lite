use crate::prelude::{Error, Result};
use crate::{
    AppState, BatchError, BatchJobInfo, BatchJobMetrics, BatchJobMetricsReport, BucketPrefix,
    InfraState, ItemOrErr, ObjectInfo, ObjectLayer, WalkOptions, batch_log_if,
};
use std::time::Duration;
use std::collections::HashMap;
use s3lite_time::Timestamp;
use s3lite_ctx::Ctx;
use crate::batch_handlers::constants::{BATCH_JOB_REPORTS_PREFIX, OLD_JOBS_EXPIRATION};
use crate::batch_handlers::batch_object::batch_time_since;
use crate::batch_handlers::batch_job_request::BatchJobRequest;
use crate::batch_handlers::batch_job_metric::BatchJobMetric;
use crate::batch_handlers::batch_job_trace::BatchJobTrace;
use crate::batch_handlers::obj_trace_infoer::ObjTraceInfoer;

impl BatchJobMetrics {
pub fn report(&self, job_id: &str) -> BatchJobMetricsReport {
        let mut report = BatchJobMetricsReport { collected_at: Timestamp::now(), jobs: HashMap::new(), ..Default::default() };
        let all = self.metrics.read();

        if job_id.is_empty() {
            report.jobs.extend(all.iter().map(|(id, job)| (id.clone(), job.status_metric())));
        } else if let Some(job) = all.get(job_id) {
            report.jobs.insert(job_id.to_string(), job.status_metric());
        }
        report
    }

// keep job metrics for some time after the job is completed
    // in-case some one wants to look at the older results.
    pub async fn purge_job_metrics(&self, ctx: &Ctx, infra: &InfraState, period: Duration) {
        let mut ticker = tokio::time::interval(period);
        ticker.tick().await; // The reference's ticker first fires after the period

        loop {
            tokio::select! {
                _ = ctx.cancelled() => {
                    return;
                }
                _ = ticker.tick() => {
                    self.purge_old_jobs(ctx, infra).await;
                }
            }
        }
    }

// Forgets the metrics of the finished jobs that are old, and removes those jobs.
    async fn purge_old_jobs(&self, ctx: &Ctx, infra: &InfraState) {
        let is_old = |info: &BatchJobInfo| batch_time_since(info.last_update) > OLD_JOBS_EXPIRATION && (info.complete || info.failed);
        let old_job_ids: Vec<String> = self.metrics.read().iter().filter(|(_, info)| is_old(info)).map(|(id, _)| id.clone()).collect();
        for job_id in old_job_ids {
            self.delete(&job_id);
            let job = BatchJobRequest { id: job_id, ..Default::default() };
            if let Some(object_layer) = infra.object_layer() {
                let _ = job.delete(ctx, &*object_layer).await;
            }
        }
    }

// load metrics from disk on startup
    pub async fn init(&self, ctx: &Ctx, object_api: &dyn ObjectLayer) -> Result<()> {
        let ctx = ctx.child();
        let loaded = self.load_reports(&ctx, object_api).await;
        ctx.cancel();
        loaded
    }

async fn load_reports(&self, ctx: &Ctx, object_api: &dyn ObjectLayer) -> Result<()> {
        let (result_tx, mut result_ch) = tokio::sync::mpsc::channel::<ItemOrErr<ObjectInfo>>(1);
        let reports = BucketPrefix::new(object_api.sys_dirs().meta(), BATCH_JOB_REPORTS_PREFIX);
        object_api.walk(ctx, reports, result_tx, WalkOptions::default()).await?;

        while let Some(result) = result_ch.recv().await {
            if let Some(error) = result.err {
                return Err(error);
            }
            self.remember_report(ctx, object_api, &result.item.name).await;
        }
        Ok(())
    }

// Keeps the metrics of the job whose report is saved at `report_path`.
    async fn remember_report(&self, ctx: &Ctx, object_api: &dyn ObjectLayer, report_path: &str) {
        let mut info = BatchJobInfo::default();
        if let Err(error) = info.load_by_path(ctx, object_api, report_path).await {
            if !s3lite_errkit::has(&error, &BatchError::NoSuchJob) {
                batch_log_if(ctx, Some(&error), &[]);
            }
            return;
        }
        self.metrics.write().insert(info.job_id.clone(), info);
    }

pub fn delete(&self, job_id: &str) {
        self.metrics.write().remove(job_id);
    }

pub fn save(&self, job_id: &str, info: &BatchJobInfo) {
        self.metrics.write().insert(job_id.to_string(), info.clone());
    }

pub fn trace(&self, app: &'static AppState, metric: BatchJobMetric, job: &str, attempts: i64) -> Box<dyn Fn(&dyn ObjTraceInfoer, Option<&Error>) + Send + Sync> {
        let trace = BatchJobTrace { metric, job: job.to_string(), start_time: std::time::SystemTime::now(), attempts };
        Box::new(move |object: &dyn ObjTraceInfoer, error: Option<&Error>| trace.publish(app, object, error))
    }
}
#[cfg(test)]
#[path = "batch_job_metrics_tests.rs"]
mod batch_job_metrics_tests;
