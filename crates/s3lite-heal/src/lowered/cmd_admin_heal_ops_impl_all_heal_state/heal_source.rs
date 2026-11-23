use s3lite_admin_types as admin_types;

// healSource denotes single entity and heal option.
#[derive(Debug, Clone, Default)]
pub struct HealSource {
    pub bucket: String,
    pub object: String,
    pub version_id: String,
    pub no_wait: bool,                     // a non blocking call, if task queue is full return right away.
    pub opts: Option<admin_types::HealOpts>,   // optional heal option overrides default setting
}
