use crate::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;

/// What deleting one user leaves to clean up: the replication context carrying the revocation boundary of the user,
/// and the cleanup failures collected so far (a failed cleanup never undoes the committed deletion).
pub(super) struct DeletionCleanup<'a> {
    pub(super) ctx: Ctx,
    pub(super) access_key: &'a str,
    pub(super) boundary: Timestamp,
    pub(super) failures: Vec<Option<Error>>,
    // the revocation is retained: the user stays
    pub(super) stays: bool,
}

impl<'a> DeletionCleanup<'a> {
    pub(super) fn new(ctx: &Ctx, access_key: &'a str, boundary: Timestamp) -> Self {
        Self { ctx: with_iam_replication_time(ctx, boundary.clone()), access_key, boundary, failures: Vec::new(), stays: false }
    }

    // A stale update means a newer revision already took over: not a failure.
    pub(super) fn record(&mut self, outcome: Result<()>) {
        if let Err(error) = outcome
            && !s3lite_errkit::has(&error, &IamRevisionError::StaleUpdate) {
                self.failures.push(Some(error));
            }
    }
}
