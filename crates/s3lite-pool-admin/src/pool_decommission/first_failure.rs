use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;

// Remembers the first failure of the buckets of a decommission, and logs the later ones.
#[derive(Default)]
pub struct FirstFailure(pub(super) Option<Error>);

impl FirstFailure {
pub(super) fn record(&mut self, ctx: &Ctx, bucket: &DecomBucketInfo, err: Error) {
        if self.0.is_none() {
            self.0 = Some(err);
        } else {
            // Only the first error is returned; log the others.
            decom_log_if(ctx, Some(&anyhow!("decommission of bucket {}: {}", bucket, err)), &[]);
        }
    }
}
