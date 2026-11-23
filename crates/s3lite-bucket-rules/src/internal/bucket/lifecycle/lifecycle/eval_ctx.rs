use s3lite_time::Timestamp;
use crate::internal::bucket::lifecycle::lifecycle::ObjectOpts;

/// What the object being evaluated looks like at the moment it is evaluated.
pub(super) struct EvalCtx<'a> {
    pub(super) obj: &'a ObjectOpts,
    pub(super) now: Timestamp,
    pub(super) remaining_versions: isize,
}
