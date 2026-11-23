use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::cmd::RestoreConvergence::{RestoreCommitted, RestoreConverged, RestoreIncomplete, RestoreStopped};
use crate::restore_stage::restore_publication::RestorePublication;
use crate::restore_stage::restore_lock_fn::RestoreLockFn;
use crate::restore_stage::restore_convergence::RestoreConvergence;

/// Methods of `ErasureObjects` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ErasureObjectsRestoreStage3 {
    // convergeRestore settles a publication while the caller holds the object
    // lock. When every drive still holds what the version held before the commit,
    // what the commit wrote, or what an earlier pass wrote, it either finds the
    // copy on a write quorum, or writes the unrestored version to every drive
    // that holds the version. It deletes no directory: an unreferenced staged
    // directory is left to abandoned-data cleanup. Any other entry stops it, so
    // that it never overwrites what someone else wrote between two passes.
    async fn converge_restore(&self, ctx: &Ctx, publication: &RestorePublication) -> (RestoreConvergence, Option<Error>);
    /// One pass; an error means that a drive holds an entry the publication does not know.
    async fn converge_checked(&self, ctx: &Ctx, publication: &RestorePublication) -> Result<(RestoreConvergence, Option<Error>)>;
    /// One convergence pass under the object lock, taken afresh.
    async fn converge_under_lock(&self, publication: &RestorePublication, lock: &RestoreLockFn) -> Result<(RestoreConvergence, Option<Error>)>;
    // recoverRestorePublication retries a convergence in memory, for a bounded
    // time, each pass under the object lock taken afresh. A restart loses the
    // retries; the version then stays as the drives hold it, see the design's
    // excluded residuals.
    fn recover_restore_publication(&self, publication: RestorePublication, lock: RestoreLockFn);
    async fn converge_with_retries(&self, publication: &RestorePublication, lock: &RestoreLockFn);
    fn log_restore_not_converged(&self, publication: &RestorePublication, error: Option<&Error>);
}

impl ErasureObjectsRestoreStage3 for ErasureObjects {
    // convergeRestore settles a publication while the caller holds the object
    // lock. When every drive still holds what the version held before the commit,
    // what the commit wrote, or what an earlier pass wrote, it either finds the
    // copy on a write quorum, or writes the unrestored version to every drive
    // that holds the version. It deletes no directory: an unreferenced staged
    // directory is left to abandoned-data cleanup. Any other entry stops it, so
    // that it never overwrites what someone else wrote between two passes.
    async fn converge_restore(&self, ctx: &Ctx, publication: &RestorePublication) -> (RestoreConvergence, Option<Error>) {
        match self.converge_checked(ctx, publication).await {
            Ok(settled) => settled,
            Err(error) => (RestoreStopped, Some(error)),
        }
    }

    /// One pass; an error means that a drive holds an entry the publication does not know.
    async fn converge_checked(&self, ctx: &Ctx, publication: &RestorePublication) -> Result<(RestoreConvergence, Option<Error>)> {
        let disks = self.get_disks();
        let (held, published, _) = publication.classify(ctx, &disks).await?;
        if published >= publication.quorum {
            self.add_partial(&publication.bucket, &publication.object, &publication.version_id);
            return Ok((RestoreCommitted, None));
        }
        let mut slots = shuffle_disks(&disks, &publication.dist);
        let mut files: Vec<FileInfo> = vec![FileInfo::default(); slots.len()];
        for (slot, drive_held) in held.iter().enumerate() {
            if *drive_held {
                files[slot] = publication.conv[slot].clone();
            } else {
                slots[slot] = None;
            }
        }
        let (_, write_error) = write_unique_file_info(ctx, &slots, MetaTarget { origbucket: "", bucket: &publication.bucket, prefix: &publication.object, quorum: publication.quorum as i64 }, &files).await;

        let (held, published, converged) = publication.classify(ctx, &disks).await?;
        let holding = held.iter().filter(|drive_held| **drive_held).count();
        if published == 0 && ((converged == holding) & (converged >= publication.quorum)) {
            return Ok((RestoreConverged, None));
        }
        Ok((RestoreIncomplete, Some(write_error.unwrap_or(ErasureError::WriteQuorum.into()))))
    }

    /// One convergence pass under the object lock, taken afresh.
    async fn converge_under_lock(&self, publication: &RestorePublication, lock: &RestoreLockFn) -> Result<(RestoreConvergence, Option<Error>)> {
        let ctx = GLOBAL_CONTEXT.with_timeout(*self.deps.ilm.restore_cleanup_timeout.read());
        let pass = match lock(ctx.clone()).await {
            Err(error) => Err(error),
            Ok((lock_context, unlock)) => {
                let outcome = self.converge_restore(&lock_context.context(), publication).await;
                unlock();
                Ok(outcome)
            }
        };
        ctx.cancel();
        pass
    }

    // recoverRestorePublication retries a convergence in memory, for a bounded
    // time, each pass under the object lock taken afresh. A restart loses the
    // retries; the version then stays as the drives hold it, see the design's
    // excluded residuals.
    fn recover_restore_publication(&self, publication: RestorePublication, lock: RestoreLockFn) {
        let erasure_objects = self.clone();
        tokio::spawn(async move { erasure_objects.converge_with_retries(&publication, &lock).await });
    }

    async fn converge_with_retries(&self, publication: &RestorePublication, lock: &RestoreLockFn) {
        let mut last_error: Option<Error> = Some(anyhow::Error::new(RestoreError::RestoreNotConverged));
        let delays = self.deps.ilm.restore_publication_delays.read().clone();
        for delay in delays {
            if !sleep_unless_cancelled(&self.deps.ilm.restore_shutdown, delay).await {
                return;
            }
            let (outcome, error) = match self.converge_under_lock(publication, lock).await {
                Ok(pass) => pass,
                Err(lock_error) => {
                    last_error = Some(lock_error);
                    continue;
                }
            };
            last_error = error;
            if matches!(outcome, RestoreConverged | RestoreCommitted) {
                return;
            }
            if outcome == RestoreStopped {
                break;
            }
        }
        self.log_restore_not_converged(publication, last_error.as_ref());
    }

    fn log_restore_not_converged(&self, publication: &RestorePublication, error: Option<&Error>) {
        let attempt = publication.attempt.as_ref().map(|attempt| attempt.id.clone()).unwrap_or_default();
        storage_log_if(&GLOBAL_CONTEXT, Some(&anyhow!("{}: {}/{}({}), attempt {:?}, data dir {}: {}",
            RestoreError::RestoreNotConverged, publication.bucket, publication.object, publication.version_id, attempt, publication.data_dir,
            error.map(ToString::to_string).unwrap_or("<nil>".to_string()))), &[]);
    }
}
