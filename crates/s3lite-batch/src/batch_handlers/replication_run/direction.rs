use crate::{
    BatchJobReplicateV1, is_batch_job_stopped, is_err_object_locked, is_err_object_not_found,
    is_err_version_not_found,
};
use crate::prelude::Error;
use crate::s3_client as s3c;
use s3lite_ctx::Ctx;
use crate::batch_handlers::replication_run::verdict::Verdict;

/// Which way a replication job copies.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Direction {
    /// From the remote source into a bucket of this cluster.
    Pull,
    /// From a bucket of this cluster to the remote target.
    Push,
}

impl Direction {
/// The bucket the progress of the job records as the last one replicated.
    pub(super) fn tracked_bucket(self, replication: &BatchJobReplicateV1) -> &str {
        match self {
            Direction::Pull => &replication.target.bucket,
            Direction::Push => &replication.source.bucket,
        }
    }

pub(super) fn judge(self, ctx: &Ctx, error: &Error) -> Verdict {
        if is_batch_job_stopped(error) {
            return Verdict::Stop;
        }
        if ctx.err().is_some() {
            return Verdict::Ignore;
        }
        match self {
            Direction::Pull if is_err_object_locked(error) => return Verdict::Skip,
            // A failed precondition means the object is copied over already.
            Direction::Push if s3c::to_error_response(error).code == "PreconditionFailed" => return Verdict::Ignore,
            _ => {}
        }
        // The object must be deleted concurrently: allow these failures but do not count them.
        if is_err_version_not_found(error) || is_err_object_not_found(error) {
            return Verdict::Ignore;
        }
        Verdict::Fail
    }
}

#[cfg(test)]
#[path = "direction_tests.rs"]
mod direction_tests;
