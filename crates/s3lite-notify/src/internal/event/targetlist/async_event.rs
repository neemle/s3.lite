use s3lite_bucket_rules::internal::event::{Event, TargetIDSet};

pub(crate) struct AsyncEvent {
    pub ev: Event,
    pub target_set: TargetIDSet,
}
