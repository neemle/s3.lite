use s3lite_types::reloc::ilm::LcEventSrc;
use s3lite_types::cmd::ObjectInfo;
use s3lite_bucket_rules::internal::bucket::lifecycle;

#[derive(Debug, Clone, Default)]
pub struct TransitionTask {
    pub obj_info: ObjectInfo,
    pub src: LcEventSrc,
    pub event: lifecycle::Event,
}
