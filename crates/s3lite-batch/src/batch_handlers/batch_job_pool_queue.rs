use crate::batch_handlers::batch_job_pool::BatchJobPool;
use crate::prelude::Result;
use crate::{
    BatchJobOwner, RequestError,
};
use std::sync::Arc;
use crate::batch_handlers::batch_spawn::spawn_batch_worker;
use crate::batch_handlers::batch_job_request::BatchJobRequest;

// BatchJobPool batch job pool

impl BatchJobPool {
// ResizeWorkers sets replication workers pool to new size
    pub fn resize_workers(self: &Arc<Self>, size: i64) {
        let _guard = self.mu.lock();

        while self.worker_size.load(std::sync::atomic::Ordering::SeqCst) < size {
            self.worker_size.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            spawn_batch_worker(self);
        }
        while self.worker_size.load(std::sync::atomic::Ordering::SeqCst) > size {
            self.worker_size.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
            let pool = self.clone();
            tokio::spawn(async move {
                tokio::select! {
                    _ = pool.worker_kill_ch.send(()) => {}
                    _ = pool.ctx.cancelled() => {}
                }
            });
        }
    }

pub fn queue_job(&self, mut request: BatchJobRequest) -> Result<()> {
        if request.id.is_empty() {
            return Err(RequestError::InvalidArgument.into());
        }
        let mut state = self.jmu.lock();
        if let Some(error) = self.ctx.err() {
            return Err(error.into());
        }
        if let Some(owner) = state.job_owners.get(&request.id) {
            if owner.state == "canceled" {
                return Err(anyhow::Error::from(s3lite_ctx::CtxError::Canceled));
            }
            return Ok(());
        }
        request.ctx = self.ctx.child();
        let id = request.id.clone();
        let request = Arc::new(request);
        let mut owner = BatchJobOwner { req: Some(request.clone()), state: "queued".to_string(), ..Default::default() };
        // A full channel retains explicit pending work owned by the scheduler.
        // The durable submission still succeeds and cannot become ownerless.
        if self.job_ch.try_send(request).is_err() {
            owner.state = "paused".to_string();
        }
        state.job_owners.insert(id, owner);
        Ok(())
    }

pub fn canceler(&self, job_id: &str, cancel: bool) -> Result<()> {
        let mut state = self.jmu.lock();
        if !cancel {
            return Ok(());
        } // Worker completion uses its generation token.
        if let Some(owner) = state.job_owners.get(job_id) {
            if let Some(request) = &owner.req {
                request.ctx.cancel();
            }
            state.job_owners.insert(job_id.to_string(), BatchJobOwner { state: "canceled".to_string(), ..Default::default() });
            return Ok(());
        }
        // Only startup discovery admits a manifest this node does not own yet.
        // A cancellation before that admission leaves a record that fences it;
        // once discovery has finished, nothing admits the ID again (submissions
        // use new IDs), so an unknown ID leaves no record to accumulate.
        if !state.discovery_done {
            state.job_owners.insert(job_id.to_string(), BatchJobOwner { state: "canceled".to_string(), ..Default::default() });
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "batch_job_pool_queue_tests.rs"]
mod batch_job_pool_queue_tests;
