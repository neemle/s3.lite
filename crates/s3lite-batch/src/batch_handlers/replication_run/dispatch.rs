use crate::prelude::{Error, Result};
use std::sync::Arc;
use crate::{ObjectInfo, batch_listing_error};
use s3lite_ctx::Ctx;
use crate::batch_workers::host_default_worker_count;
use crate::pkg::{env, workers};
use crate::batch_handlers::replication_run::constants::WORKERS_ENV;
use crate::batch_handlers::replication_run::stop_fn::StopFn;
use crate::batch_handlers::replication_run::replication_run::ReplicationRun;

/// Hands the objects found by a scan of the source to the workers of one attempt.
pub(crate) struct Dispatch {
    pub(super) run: Arc<ReplicationRun>,
    pub(super) ctx: Ctx,
    pub(super) stop: StopFn,
    pub(super) attempt: i64,
    pub(super) workers: Arc<workers::Workers>,
    pub(super) current_name: String,
    pub(super) skipping_versions: bool,
}

impl Dispatch {
pub(super) fn new(run: &Arc<ReplicationRun>, ctx: &Ctx, attempt: i64) -> Result<Self> {
        let default_workers = host_default_worker_count().to_string();
        let worker_count: i64 = env::get_value(WORKERS_ENV, &default_workers).parse::<i64>()?;
        Ok(Dispatch {
            run: run.clone(),
            ctx: ctx.clone(),
            stop: run.stop_handler(ctx),
            attempt,
            workers: Arc::new(workers::new(worker_count)?),
            current_name: String::new(),
            skipping_versions: false,
        })
    }

/// Ends the attempt after the scan of the source failed.
    pub(crate) fn fail_listing(&self, error: Error) {
        self.ctx.cancel_with_cause(batch_listing_error(error));
    }

/// Ends the attempt on `error`; a denial of the submitter refuses the job.
    pub fn stop(&self, error: Error) {
        (self.stop)(error);
    }

/// Copies the object on a worker, as soon as one is free.
    pub(crate) async fn submit(&mut self, is_delete_marker: bool, object: ObjectInfo) {
        if object.name != self.current_name {
            self.current_name = object.name.clone();
            // One of source/target is s3: skip a delete marker and all versions under the same object name.
            self.skipping_versions = is_delete_marker && self.run.replication.involves_s3();
        }
        if self.skipping_versions {
            return;
        }
        self.workers.take().await;
        let (run, ctx, stop, workers, attempt) = (self.run.clone(), self.ctx.clone(), self.stop.clone(), self.workers.clone(), self.attempt);
        tokio::spawn(async move {
            run.replicate_object(&ctx, &object, attempt, &stop).await;
            workers.give();
        });
    }

pub(super) async fn wait_for_workers(&self) {
        self.workers.wait().await;
    }
}
