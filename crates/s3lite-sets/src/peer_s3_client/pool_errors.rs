use crate::prelude::*;
use s3lite_ctx::Ctx;
use crate::peer_s3_client::s3_peer::reduce_bucket_errs;

/// The error slots of the peers that serve one pool, taken out of the per-peer errors of a fan-out.
pub(super) struct PoolErrors {
    pub(super) slots: Vec<Option<Error>>,
}

impl PoolErrors {
pub(super) fn read_quorum(&self) -> usize {
        self.slots.len() / 2
    }

pub(super) fn write_quorum(&self) -> usize {
        self.slots.len() / 2 + 1
    }

/// The error that survives `quorum` agreeing slots, ignoring the errors a bucket operation tolerates.
    pub(super) fn reduce(&mut self, ctx: &Ctx, quorum: usize) -> Option<Error> {
        reduce_bucket_errs(ctx, &mut self.slots, quorum)
    }
}
