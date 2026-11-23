use crate::*;
use crate::internal::bucket::lifecycle;

// The ILM evaluation of one version.
pub struct EvaluatedVersion {
    pub event: lifecycle::Event,
    pub object_info: ObjectInfo,
    pub versioned: bool,
}
